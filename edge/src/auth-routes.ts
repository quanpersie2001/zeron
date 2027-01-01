import { bearerFromRequest, verifyToken } from "./auth";
import type { Env } from "./env";
import {
  captureWorkerError,
  CloudflareInternalDurableObjectError,
  OverloadedDurableObjectError,
  purgeUserErrors,
  TransientDurableObjectError
} from "./errors";
import { cleanImage } from "./image-check";
import { nameProblem } from "./names";
import { MAX_LIVE_STEP_UPS, STEP_UP_TTL_MS, newStepUpToken, stepUpHash, stepUpRequired } from "./step-up";
import { callUserDirectory, userDirectoryStub, type MemberProfile, type UserDirectory } from "./user-directory";
import { deleteUserBlobs } from "./user-images";
import { ensureAccountPurge } from "./account-purge";
import {
  WorkOsAuthFailed,
  createOrg,
  deleteOrg,
  deleteUser,
  exchange,
  getUser,
  listOrgMembers,
  listOrgs,
  refresh,
  updateUserName,
  type OrgMembership,
  type WireProfile
} from "./workos";

const json = (value: unknown, status = 200): Response =>
  new Response(JSON.stringify(value), {
    status,
    headers: { "content-type": "application/json" }
  });

const notConfigured = (): Response => json({ error: "workos not configured" }, 501);

const authFailed = (e: unknown): Response =>
  json({ error: e instanceof WorkOsAuthFailed ? e.message : "authentication failed" }, 401);

const personalOrgName = (user: { firstName: string | null; email: string }): string => {
  const first = user.firstName?.trim();
  if (first) return `${first}'s workspace`.slice(0, MAX_NAME_LENGTH);
  const local = user.email.split("@")[0]?.trim();
  if (local) return `${local}'s workspace`.slice(0, MAX_NAME_LENGTH);
  return "Personal workspace";
};

const pickDefaultOrg = (orgs: readonly OrgMembership[]): OrgMembership | undefined =>
  orgs.find((o) => o.role === "admin") ?? orgs[0];

const ensurePersonalOrg = async (
  env: Env,
  apiKey: string,
  user: { id: string; firstName: string | null; email: string }
): Promise<string | undefined> => {
  const existing = await listOrgs(apiKey, user.id);
  const picked = pickDefaultOrg(existing);
  if (picked) return picked.organizationId;

  const claim = env.USER_DIRECTORY
    ? await callUserDirectory(env, (d) => d.claimOrgCreation(user.id), { safeToRetry: false })
    : undefined;
  if (claim && "organizationId" in claim) {
    if (claim.organizationId) return claim.organizationId;
    return pickDefaultOrg(await listOrgs(apiKey, user.id))?.organizationId;
  }
  const release = async () => {
    if (claim && env.USER_DIRECTORY) {
      await callUserDirectory(env, (d) => d.releaseOrgCreation(user.id, claim.claimId), {
        safeToRetry: false
      });
    }
  };
  let recheck: OrgMembership | undefined;
  try {
    recheck = pickDefaultOrg(await listOrgs(apiKey, user.id));
  } catch (e) {
    await release().catch((re: unknown) =>
      console.warn("auth/exchange: releasing creation claim after listOrgs failed", String(re))
    );
    throw e;
  }
  if (recheck) {
    await release().catch(() => undefined);
    return recheck.organizationId;
  }
  let created: { organizationId: string };
  try {
    created = await createOrg(apiKey, user.id, personalOrgName(user));
  } catch (e) {
    await release().catch((re: unknown) =>
      console.warn("auth/exchange: releasing creation claim after createOrg failed", String(re))
    );
    throw e;
  }
  if (claim && env.USER_DIRECTORY) {
    await callUserDirectory(env, (d) => d.finishOrgCreation(user.id, claim.claimId, created.organizationId), {
      safeToRetry: false
    }).catch((e: unknown) => console.error("auth/exchange: recording a creation failed", String(e)));
  }
  return created.organizationId;
};

const scopeExchangeToPersonalOrg = async (
  env: Env,
  apiKey: string,
  exchanged: Awaited<ReturnType<typeof exchange>>
): Promise<Awaited<ReturnType<typeof exchange>>> => {
  try {
    const verified = await verifyToken(env, exchanged.accessToken);
    if (verified?.orgId) return exchanged;
    const orgId = await ensurePersonalOrg(env, apiKey, exchanged.user);
    if (!orgId) return exchanged;
    const scoped = await refresh(env, apiKey, exchanged.refreshToken, orgId);
    return {
      ...exchanged,
      accessToken: scoped.accessToken,
      refreshToken: scoped.refreshToken
    };
  } catch (e) {
    console.warn("auth/exchange: scoping personal workspace failed", e instanceof Error ? e.message : String(e));
    return exchanged;
  }
};

const bodyJson = async <T>(request: Request): Promise<T | undefined> => {
  try {
    return (await request.json()) as T;
  } catch {
    return undefined;
  }
};

const mintStepUp = async (env: Env, userId: string): Promise<{ token: string; expiresAt: number } | undefined> => {
  const directory = userDirectoryStub(env);
  if (!directory) return undefined;
  const token = newStepUpToken();
  try {
    const expiresAt = await directory.issueStepUp(userId, (await stepUpHash(token))!, STEP_UP_TTL_MS, MAX_LIVE_STEP_UPS);
    return { token, expiresAt };
  } catch (e) {
    console.warn("auth/exchange: minting a step-up failed", e instanceof Error ? e.name : "error");
    return undefined;
  }
};

export const handleAuthRoute = async (
  request: Request,
  env: Env,
  url: URL,
  ctx?: ExecutionContext
): Promise<Response | undefined> => {
  const parts = url.pathname.split("/").filter(Boolean);
  if (parts[0] !== "auth") return undefined;
  const apiKey = env.WORKOS_API_KEY;

  if (parts[1] === "exchange" && parts.length === 2 && request.method === "POST") {
    if (!apiKey) return notConfigured();
    const body = await bodyJson<{ code?: string }>(request);
    if (typeof body?.code !== "string") return json({ error: "missing code" }, 400);
    let exchanged: Awaited<ReturnType<typeof exchange>>;
    try {
      exchanged = await exchange(env, apiKey, body.code);
    } catch (e) {
      return authFailed(e);
    }
    exchanged = await scopeExchangeToPersonalOrg(env, apiKey, exchanged);
    const stepUp = await mintStepUp(env, exchanged.user.id);
    return json(stepUp ? { ...exchanged, stepUp } : exchanged);
  }

  if (parts[1] === "refresh" && parts.length === 2 && request.method === "POST") {
    if (!apiKey) return notConfigured();
    const body = await bodyJson<{ refreshToken?: string; organizationId?: string }>(request);
    if (typeof body?.refreshToken !== "string") return json({ error: "missing refreshToken" }, 400);
    if (body.organizationId !== undefined && typeof body.organizationId !== "string") {
      return json({ error: "missing refreshToken" }, 400);
    }
    try {
      return json(await refresh(env, apiKey, body.refreshToken, body.organizationId));
    } catch (e) {
      console.warn(
        "auth/refresh failed",
        request.headers.get("cf-connecting-ip") ?? "unknown-ip",
        `token:${body.refreshToken.slice(0, 6)}…len${body.refreshToken.length}`,
        e instanceof WorkOsAuthFailed ? e.message : String(e)
      );
      return authFailed(e);
    }
  }

  if (parts[1] === "orgs" && parts.length === 2 && request.method === "GET") {
    if (!apiKey) return notConfigured();
    const token = bearerFromRequest(request);
    const caller = token ? await verifyToken(env, token) : undefined;
    if (!caller) return json({ error: "invalid or missing bearer token" }, 401);
    try {
      const orgs = await listOrgs(apiKey, caller.userId);
      // Older mobile clients use the first membership if the token has no scope.
      const preferred = orgs.find((org) => org.organizationId === caller.orgId) ?? pickDefaultOrg(orgs);
      return json({ orgs: preferred ? [preferred, ...orgs.filter((org) => org !== preferred)] : [] });
    } catch (e) {
      return authFailed(e);
    }
  }

  if (parts[1] === "avatars" && parts.length === 3 && request.method === "GET") {
    return avatar(env, parts[2]!);
  }

  if (parts[1] === "me" && parts.length === 2 && ["GET", "PATCH", "DELETE"].includes(request.method)) {
    if (!apiKey) return notConfigured();
    const caller = await settingsCaller(request, env);
    if (caller instanceof Response) return caller;
    if (request.method === "GET") return getMe(env, url, apiKey, caller.userId);
    if (request.method === "PATCH") return patchMe(request, env, url, apiKey, caller.userId);
    return deleteMe(request, env, apiKey, caller.userId);
  }

  if (parts[1] === "me" && parts.length === 3 && parts[2] === "photo" && (request.method === "PUT" || request.method === "DELETE")) {
    if (!apiKey) return notConfigured();
    const caller = await settingsCaller(request, env);
    if (caller instanceof Response) return caller;
    return request.method === "PUT"
      ? putPhoto(request, env, url, apiKey, caller.userId)
      : setPhoto(env, url, apiKey, caller.userId, null);
  }

  if (parts[1] === "me" && parts[2] === "images" && ((parts.length === 3 && request.method === "PUT") || (parts.length === 4 && request.method === "DELETE"))) {
    const caller = await settingsCaller(request, env);
    if (caller instanceof Response) return caller;
    return request.method === "PUT" ? putImage(request, env, url, caller.userId, ctx) : deleteImage(env, caller.userId, parts[3]!);
  }

  if (parts[1] === "cli" && parts[2] === "callback" && request.method === "GET") {
    return cliCallback(url);
  }

  return undefined;
};

export const MAX_NAME_LENGTH = 80;

const settingsCaller = async (request: Request, env: Env) => {
  const token = bearerFromRequest(request);
  const caller = token ? await verifyToken(env, token) : undefined;
  if (!caller) return json({ error: "invalid or missing bearer token" }, 401);
  return caller;
};

const upstream = (e: unknown, route: string): Response => {
  if (e instanceof WorkOsAuthFailed) {
    if (e.status === 422 || e.code === "invalid_request_parameters") return json({ error: "invalid" }, 400);
    console.warn(`auth/${route}: workos failed`, e.status ?? "no status", e.code ?? "no code");
  } else {
    console.warn(`auth/${route}: workos failed`, e instanceof Error ? e.name : "error");
  }
  return json({ error: "upstream" }, 502);
};

const forbidden = (): Response => json({ error: "forbidden" }, 403);
const notFound = (): Response => json({ error: "not_found" }, 404);
const invalid = (): Response => json({ error: "invalid" }, 400);
const invalidName = (reason: string): Response => json({ error: "invalid_name", reason }, 400);
const busy = (): Response => json({ error: "busy" }, 409);

const nameFrom = (body: unknown): string | undefined => {
  const name = (body as { name?: unknown } | undefined)?.name;
  if (typeof name !== "string") return undefined;
  const trimmed = name.trim();
  return trimmed.length >= 1 && trimmed.length <= MAX_NAME_LENGTH ? trimmed : undefined;
};

export const splitName = (name: string): { firstName: string; lastName: string } => {
  const match = /^(\S+)\s+([\s\S]*)$/.exec(name.trim());
  return match ? { firstName: match[1]!, lastName: match[2]!.trim() } : { firstName: name.trim(), lastName: "" };
};

const fullName = (first: string | null, last: string | null): string => [first, last].filter(Boolean).join(" ");

export const MAX_PHOTO_BYTES = 1_000_000;
export const MAX_TITLE_LENGTH = 80;
const PHOTO_KEY = /^[0-9a-f]{32}$/;
const PHOTO_CACHE = "public, max-age=31536000, immutable";
const photoObject = (key: string): string => `avatars/${key}`;
const photoUrl = (url: URL, key: string): string => `${url.origin}/auth/avatars/${key}`;

interface Own {
  readonly title: string | null;
  readonly photoKey: string | null;
}

const ownProfile = async (env: Env, userId: string): Promise<Own> => {
  const directory = userDirectoryStub(env);
  if (!directory) return { title: null, photoKey: null };
  try {
    const found = (await directory.profiles([userId]))[userId];
    return { title: found?.title ?? null, photoKey: found?.photoKey ?? null };
  } catch (e) {
    console.warn("auth/me: directory read failed", e instanceof Error ? e.name : "error");
    return { title: null, photoKey: null };
  }
};

const me = (u: WireProfile, own: Own, url: URL) => ({
  firstName: u.first_name,
  lastName: u.last_name,
  email: u.email,
  name: fullName(u.first_name, u.last_name),
  title: own.title,
  avatar: own.photoKey ? photoUrl(url, own.photoKey) : u.profile_picture_url
});

const getMe = async (env: Env, url: URL, apiKey: string, userId: string): Promise<Response> => {
  let user: WireProfile;
  try {
    user = await getUser(apiKey, userId);
  } catch (e) {
    return upstream(e, "me");
  }
  return json(me(user, await ownProfile(env, userId), url));
};

const titleFrom = (value: unknown): string | null | undefined => {
  if (value === null) return null;
  if (typeof value !== "string") return undefined;
  const trimmed = value.trim();
  if (trimmed.length > MAX_TITLE_LENGTH) return undefined;
  return trimmed === "" ? null : trimmed;
};

/** `write` against the directory's row for the caller, recording them from
 * WorkOS's already-fetched profile when their webhook hasn't landed yet.
 * Undefined when there's no directory, or it won't take them (deleted). */
const withRecorded = async <T>(
  env: Env,
  user: WireProfile,
  write: (directory: NonNullable<ReturnType<typeof userDirectoryStub>>) => Promise<T | undefined>
): Promise<T | undefined> => {
  if (!env.USER_DIRECTORY) return undefined;
  const first = await callUserDirectory(env, write, { safeToRetry: false });
  if (first !== undefined) return first;
  await callUserDirectory(env, (d) => d.upsert(user), { safeToRetry: false });
  return callUserDirectory(env, write, { safeToRetry: false });
};

const unavailable = (): Response => json({ error: "unavailable" }, 503);

const putPhoto = async (request: Request, env: Env, url: URL, apiKey: string, userId: string): Promise<Response> => {
  const body = await imageBody(request);
  if (body instanceof Response) return body;
  const [type, bytes] = body;
  const key = newPhotoKey();
  await env.BLOBS.put(photoObject(key), bytes, { httpMetadata: { contentType: type, cacheControl: PHOTO_CACHE } });
  const answer = await setPhoto(env, url, apiKey, userId, key);
  if (answer.status !== 200) await env.BLOBS.delete(photoObject(key));
  return answer;
};

const imageBody = async (request: Request): Promise<[string, Uint8Array] | Response> => {
  const type = request.headers.get("content-type")?.split(";")[0]?.trim().toLowerCase() ?? "";
  if (type !== "image/png" && type !== "image/jpeg") return invalid();
  if (Number(request.headers.get("content-length") ?? "0") > MAX_PHOTO_BYTES) return json({ error: "too_large" }, 413);
  const bytes = new Uint8Array(await request.arrayBuffer());
  if (bytes.length > MAX_PHOTO_BYTES) return json({ error: "too_large" }, 413);
  const clean = cleanImage(type, bytes);
  if (!clean) return invalid();
  return [type, clean];
};

const newPhotoKey = (): string => [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, "0")).join("");

const putImage = async (
  request: Request,
  env: Env,
  url: URL,
  userId: string,
  ctx?: ExecutionContext
): Promise<Response> => {
  const body = await imageBody(request);
  if (body instanceof Response) return body;
  const [type, bytes] = body;
  const key = newPhotoKey();
  // Counted against the owner's quota first (user-directory.ts `reserveImage`),
  // so it's theirs to account for, and goes with their account.
  if (!env.USER_DIRECTORY) return unavailable();
  const rollbackImage = async (reason: string): Promise<void> => {
    await callUserDirectory(env, (d) => d.dropImage(userId, key), { safeToRetry: false }).catch((rollbackErr: unknown) => {
      console.error(reason, key, String(rollbackErr));
      if (ctx) {
        ctx.waitUntil(
          captureWorkerError(env, rollbackErr, {
            handler: "fetch",
            method: request.method,
            path: url.pathname,
            host: url.hostname,
            severity:
              rollbackErr instanceof TransientDurableObjectError ||
              rollbackErr instanceof OverloadedDurableObjectError ||
              rollbackErr instanceof CloudflareInternalDurableObjectError
                ? "warning"
                : "error"
          })
        );
      }
    });
  };
  let reserved: Awaited<ReturnType<DurableObjectStub<UserDirectory>["reserveImage"]>>;
  try {
    reserved = await callUserDirectory(env, (d) => d.reserveImage(userId, key, bytes.length), { safeToRetry: false });
  } catch (e) {
    await rollbackImage("me/images: releasing image quota after reserveImage failed");
    throw e;
  }
  switch (reserved) {
    case "ok":
      break;
    case "too_many":
      return json({ error: "too_many_images" }, 409);
    case "too_large":
      return json({ error: "image_quota" }, 413);
    case "rate_limited":
      return json({ error: "rate_limited" }, 429);
    case "deleted_user":
      return forbidden();
  }
  try {
    await env.BLOBS.put(photoObject(key), bytes, {
      httpMetadata: { contentType: type, cacheControl: PHOTO_CACHE },
      customMetadata: { owner: userId, kind: "image" }
    });
  } catch (e) {
    await rollbackImage("me/images: releasing image quota after R2 put failed");
    throw e;
  }
  return json({ key, url: photoUrl(url, key) });
};

const deleteImage = async (env: Env, userId: string, key: string): Promise<Response> => {
  if (!PHOTO_KEY.test(key)) return notFound();
  const object = await env.BLOBS.head(photoObject(key));
  if (object) {
    if (object.customMetadata?.owner !== userId || object.customMetadata?.kind !== "image") return notFound();
    await env.BLOBS.delete(photoObject(key));
    if (env.USER_DIRECTORY) {
      await callUserDirectory(env, (d) => d.dropImage(userId, key), { safeToRetry: false });
    }
    return json({ ok: true });
  }
  if (env.USER_DIRECTORY) {
    // If a prior delete removed the R2 blob and disconnected before `dropImage`
    // applied, let the authenticated owner reconcile their active reservation
    // for the same key so repeated deletes finish quota cleanup cleanly.
    const dropped = await callUserDirectory(env, (d) => d.dropImage(userId, key), { safeToRetry: false });
    if (dropped) return json({ ok: true });
  }
  return notFound();
};

const setPhoto = async (env: Env, url: URL, apiKey: string, userId: string, key: string | null): Promise<Response> => {
  let user: WireProfile;
  try {
    user = await getUser(apiKey, userId);
  } catch (e) {
    return upstream(e, "me/photo");
  }
  const set = await withRecorded(env, user, (d) => d.setPhoto(userId, key));
  if (!set) return unavailable();
  if (set.replaced && set.replaced !== key) await env.BLOBS.delete(photoObject(set.replaced));
  return json(me(user, { ...(await ownProfile(env, userId)), photoKey: key }, url));
};

const avatar = async (env: Env, key: string): Promise<Response> => {
  if (!PHOTO_KEY.test(key)) return notFound();
  const object = await env.BLOBS.get(photoObject(key));
  if (!object) return notFound();
  return new Response(object.body, {
    headers: {
      "content-type": object.httpMetadata?.contentType ?? "image/png",
      "cache-control": PHOTO_CACHE,
      "x-content-type-options": "nosniff",
      "content-security-policy": "default-src 'none'; sandbox"
    }
  });
};

const confirms = (confirm: string, email: string | null | undefined): boolean =>
  !!email && confirm.trim().toLowerCase() === email.trim().toLowerCase();

const deleteMe = async (request: Request, env: Env, apiKey: string, userId: string): Promise<Response> => {
  const body = await bodyJson<{ confirm?: unknown; stepUp?: unknown }>(request);
  const confirm = body?.confirm;
  if (typeof confirm !== "string" || confirm.trim() === "") return invalid();
  let user: WireProfile;
  try {
    user = await getUser(apiKey, userId);
  } catch (e) {
    if (e instanceof WorkOsAuthFailed && e.status === 404) return finishDeleted(env, userId, confirm);
    return upstream(e, "me");
  }
  if (!confirms(confirm, user.email)) return invalid();
  // A bearer alone never deletes an account: a fresh sign-in's ticket
  // (step-up.ts) does. Checked here, used up by the tombstone.
  if (!env.USER_DIRECTORY) return unavailable();
  const stepUp = await stepUpHash(body?.stepUp);
  if (!(await callUserDirectory(env, (d) => d.hasStepUp(userId, stepUp), { safeToRetry: true }))) {
    return stepUpRequired();
  }
  let orgs: Awaited<ReturnType<typeof listOrgs>>;
  try {
    orgs = await listOrgs(apiKey, userId);
  } catch (e) {
    return upstream(e, "me");
  }
  const locked = await lockOrgs(env, orgs.filter((o) => o.role === "admin").map((o) => o.organizationId));
  if (!locked) return busy();
  try {
    const alone: string[] = [];
    try {
      for (const org of orgs) {
        const others = (await listOrgMembers(apiKey, org.organizationId)).filter((m) => m.userId !== userId);
        if (others.length === 0) {
          alone.push(org.organizationId);
        } else if (org.role === "admin" && !others.some((m) => m.role === "admin")) {
          return json({ error: "last_admin", organization: org.name }, 409);
        }
      }
    } catch (e) {
      return upstream(e, "me");
    }
    let photoKey: string | null = null;
    try {
      photoKey = await callUserDirectory(env, (d) => d.photoKey(userId), { safeToRetry: true });
    } catch {
    }
    try {
      for (const organizationId of alone) await deleteOrg(apiKey, organizationId);
      await deleteUser(apiKey, userId);
    } catch (e) {
      return upstream(e, "me");
    }
    await tombstone(env, user, photoKey);
    await ensureAccountPurge(env, {
      userId,
      orgIds: orgs.map((o) => o.organizationId),
      source: "self",
      requestedBy: "self",
      email: user.email
    }).catch((e) => console.warn("auth/me: starting the account purge failed", e instanceof Error ? e.message : "error"));
    return json({ ok: true });
  } finally {
    await locked.release();
  }
};

export const lockOrgs = async (
  env: Env,
  orgIds: readonly string[]
): Promise<{ release: () => Promise<void> } | undefined> => {
  const noop = { release: async () => {} };
  if (!env.USER_DIRECTORY || orgIds.length === 0) return noop;
  const holder = crypto.randomUUID();
  const taken: string[] = [];
  const release = async () => {
    for (const orgId of taken) {
      await callUserDirectory(env, (d) => d.unlockOrg(orgId, holder), { safeToRetry: false }).catch(() => undefined);
    }
  };
  for (const orgId of [...new Set(orgIds)].sort()) {
    let acquired: boolean;
    try {
      acquired = await callUserDirectory(env, (d) => d.lockOrg(orgId, holder), { safeToRetry: false });
    } catch (err) {
      taken.push(orgId);
      await release();
      throw err;
    }
    if (!acquired) {
      await release();
      return undefined;
    }
    taken.push(orgId);
  }
  return { release };
};

const tombstone = async (env: Env, user: WireProfile, photoKey: string | null): Promise<void> => {
  const directory = userDirectoryStub(env);
  let images: string[] = [];
  if (directory) {
    try {
      images = await directory.takeImages(user.id);
      await directory.remove(user, new Date().toISOString());
    } catch (e) {
      console.warn("auth/me: directory tombstone failed", e instanceof Error ? e.name : "error");
    }
  }
  await deleteUserBlobs(env, user.id, photoKey, images);
  await purgeUserErrors(env, user.id);
};

const finishDeleted = async (env: Env, userId: string, confirm: string): Promise<Response> => {
  const directory = userDirectoryStub(env);
  if (!directory) return json({ ok: true });
  let live: MemberProfile | undefined;
  let photoKey: string | null = null;
  try {
    live = (await directory.profiles([userId]))[userId];
    photoKey = await directory.photoKey(userId);
  } catch (e) {
    console.warn("auth/me: directory read failed", e instanceof Error ? e.name : "error");
    return unavailable();
  }
  if (live) {
    if (live.email && !confirms(confirm, live.email)) return invalid();
    const now = new Date().toISOString();
    await tombstone(
      env,
      { id: userId, email: "", first_name: null, last_name: null, profile_picture_url: null, created_at: now, updated_at: now },
      photoKey
    );
  } else {
    let images: string[] = [];
    try {
      images = await directory.takeImages(userId);
    } catch {
    }
    await deleteUserBlobs(env, userId, photoKey, images);
    await purgeUserErrors(env, userId);
  }
  await ensureAccountPurge(env, { userId, orgIds: [], source: "self", requestedBy: "self" }).catch((e) =>
    console.warn("auth/me: starting the account purge failed", e instanceof Error ? e.message : "error")
  );
  return json({ ok: true });
};

const patchMe = async (request: Request, env: Env, url: URL, apiKey: string, userId: string): Promise<Response> => {
  const body = await bodyJson<Record<string, unknown>>(request);
  const hasName = !!body && typeof body === "object" && "name" in body;
  const hasTitle = !!body && typeof body === "object" && "title" in body;
  if (!hasName && !hasTitle) return invalid();
  const name = hasName ? nameFrom(body) : undefined;
  if (hasName && !name) return invalid();
  const problem = name ? nameProblem(name) : undefined;
  if (problem) return invalidName(problem);
  const title = hasTitle ? titleFrom(body!.title) : undefined;
  if (hasTitle && title === undefined) return invalid();
  let user: WireProfile;
  try {
    if (name) {
      const { firstName, lastName } = splitName(name);
      user = await updateUserName(apiKey, userId, firstName, lastName);
    } else {
      user = await getUser(apiKey, userId);
    }
  } catch (e) {
    return upstream(e, "me");
  }
  if (hasTitle) {
    const set = await withRecorded(env, user, async (d) => ((await d.setTitle(userId, title ?? null)) ? true : undefined));
    if (!set) return unavailable();
  }
  if (!name) return json(me(user, await ownProfile(env, userId), url));
  const directory = userDirectoryStub(env);
  if (directory) {
    try {
      await directory.upsert(user);
    } catch (e) {
      console.warn("auth/me: directory update failed", e instanceof Error ? e.name : "error");
    }
  }
  return json(me(user, await ownProfile(env, userId), url));
};

export const escapeHtml = (s: string): string =>
  s
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");

const cliPage = (body: string): string => `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<meta name="robots" content="noindex" />
<title>Zeron — sign in</title>
<style>
  body { margin: 0; min-height: 100vh; display: grid; place-items: center;
         background: #0a0a0a; color: #ededed;
         font: 15px/1.6 ui-sans-serif, system-ui, sans-serif; }
  main { max-width: 34rem; padding: 2rem; text-align: center; }
  h1 { font-size: 1.05rem; font-weight: 600; margin: 0 0 0.75rem; }
  p { color: #a1a1a1; margin: 0.25rem 0; }
  code#paste { display: block; margin: 1.25rem 0 0.75rem; padding: 0.9rem 1rem;
         background: #171717; border: 1px solid #2e2e2e; border-radius: 8px;
         font: 13px/1.5 ui-monospace, monospace; word-break: break-all;
         user-select: all; cursor: pointer; }
  button { margin-top: 0.25rem; padding: 0.45rem 1rem; border-radius: 8px;
         border: 1px solid #2e2e2e; background: #ededed; color: #0a0a0a;
         font: 500 13px ui-sans-serif, system-ui, sans-serif; cursor: pointer; }
</style>
</head>
<body><main>${body}</main></body>
</html>`;

const html = (body: string, status = 200): Response =>
  new Response(body, { status, headers: { "content-type": "text/html; charset=utf-8" } });

const cliCallback = (url: URL): Response => {
  const code = url.searchParams.get("code");
  const state = url.searchParams.get("state");
  const denied = url.searchParams.get("error");
  if (denied || !code || !state) {
    const detail = denied
      ? `Sign-in was not completed (${escapeHtml(denied)}).`
      : "This link is missing its sign-in code.";
    return html(
      cliPage(`<h1>Sign-in failed</h1><p>${detail}</p><p>Start again from your terminal.</p>`),
      400
    );
  }
  const paste = `${escapeHtml(state)}.${escapeHtml(code)}`;
  return html(
    cliPage(
      `<h1>Almost there</h1>
<p>Paste this code into the terminal that asked for it:</p>
<code id="paste">${paste}</code>
<button onclick="navigator.clipboard.writeText(document.getElementById('paste').textContent).then(()=>{this.textContent='Copied'})">Copy code</button>
<p style="margin-top:1rem;font-size:13px">This code expires in a few minutes and only works on the device that started sign-in.</p>`
    )
  );
};
