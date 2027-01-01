import type { Env } from "./env";

const API = "https://api.workos.com";

export class WorkOsAuthFailed extends Error {
  constructor(
    message: string,
    readonly status?: number,
    readonly code?: string
  ) {
    super(message);
  }
}

export interface ExchangeResult {
  readonly user: {
    readonly id: string;
    readonly email: string;
    readonly emailVerified: boolean;
    readonly firstName: string | null;
    readonly lastName: string | null;
  };
  readonly accessToken: string;
  readonly refreshToken: string;
}

export interface RefreshResult {
  readonly accessToken: string;
  readonly refreshToken: string;
}

export interface OrgMembership {
  readonly id: string;
  readonly organizationId: string;
  readonly name: string;
  readonly role: string | null;
}

interface WireUser {
  id: string;
  email: string;
  email_verified?: boolean;
  first_name: string | null;
  last_name: string | null;
}

interface WireAuthResponse {
  user: WireUser;
  access_token: string;
  refresh_token: string;
}

interface WireMembership {
  id: string;
  organization_id: string;
  organization_name?: string | null;
  role?: { slug?: string | null } | null;
}

const failed = async (res: Response): Promise<never> => {
  let message = "authentication failed";
  let code: string | undefined;
  try {
    const body = (await res.json()) as { message?: string; error_description?: string; error?: string; code?: unknown };
    message = body.message ?? body.error_description ?? body.error ?? message;
    if (typeof body.code === "string") code = body.code;
  } catch {
  }
  throw new WorkOsAuthFailed(message, res.status, code);
};

const post = async (apiKey: string, path: string, body: unknown): Promise<Response> =>
  fetch(`${API}${path}`, {
    method: "POST",
    headers: {
      authorization: `Bearer ${apiKey}`,
      "content-type": "application/json"
    },
    body: JSON.stringify(body)
  });

export const exchange = async (env: Env, apiKey: string, code: string): Promise<ExchangeResult> => {
  const res = await fetch(`${API}/user_management/authenticate`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      client_id: env.WORKOS_CLIENT_ID,
      client_secret: apiKey,
      grant_type: "authorization_code",
      code
    })
  });
  if (!res.ok) return failed(res);
  const r = (await res.json()) as WireAuthResponse;
  return {
    user: {
      id: r.user.id,
      email: r.user.email,
      emailVerified: r.user.email_verified === true,
      firstName: r.user.first_name,
      lastName: r.user.last_name
    },
    accessToken: r.access_token,
    refreshToken: r.refresh_token
  };
};

export const refresh = async (
  env: Env,
  apiKey: string,
  refreshToken: string,
  organizationId?: string
): Promise<RefreshResult> => {
  const res = await fetch(`${API}/user_management/authenticate`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      client_id: env.WORKOS_CLIENT_ID,
      client_secret: apiKey,
      grant_type: "refresh_token",
      refresh_token: refreshToken,
      ...(organizationId ? { organization_id: organizationId } : {})
    })
  });
  if (!res.ok) return failed(res);
  const r = (await res.json()) as WireAuthResponse;
  return { accessToken: r.access_token, refreshToken: r.refresh_token };
};

export const listOrgs = async (apiKey: string, userId: string): Promise<OrgMembership[]> => {
  const params = new URLSearchParams({ user_id: userId, statuses: "active", limit: "100" });
  const res = await fetch(`${API}/user_management/organization_memberships?${params}`, {
    headers: { authorization: `Bearer ${apiKey}` }
  });
  if (!res.ok) return failed(res);
  const r = (await res.json()) as { data: WireMembership[] };
  return r.data.map((m) => ({
    id: m.id,
    organizationId: m.organization_id,
    name: m.organization_name ?? m.organization_id,
    role: m.role?.slug ?? null
  }));
};

export const createOrg = async (
  apiKey: string,
  userId: string,
  name: string
): Promise<{ organizationId: string }> => {
  const orgRes = await post(apiKey, "/organizations", { name });
  if (!orgRes.ok) return failed(orgRes);
  const org = (await orgRes.json()) as { id: string };
  const withRole = await post(apiKey, "/user_management/organization_memberships", {
    user_id: userId,
    organization_id: org.id,
    role_slug: "admin"
  });
  if (!withRole.ok) {
    const fallback = await post(apiKey, "/user_management/organization_memberships", {
      user_id: userId,
      organization_id: org.id
    });
    if (!fallback.ok) return failed(fallback);
  }
  return { organizationId: org.id };
};

export interface WireProfile {
  readonly id: string;
  readonly email: string;
  readonly email_verified?: boolean;
  readonly first_name: string | null;
  readonly last_name: string | null;
  readonly profile_picture_url: string | null;
  readonly created_at: string;
  readonly updated_at: string;
}

export interface OrgMember {
  readonly membershipId: string;
  readonly userId: string;
  readonly role: string | null;
  readonly status: string;
  readonly createdAt: string;
}

export const SETTINGS_LIST_CAP = 200;

const call = (apiKey: string, method: string, path: string, body?: unknown): Promise<Response> =>
  fetch(`${API}${path}`, {
    method,
    headers: {
      authorization: `Bearer ${apiKey}`,
      ...(body === undefined ? {} : { "content-type": "application/json" })
    },
    ...(body === undefined ? {} : { body: JSON.stringify(body) })
  });

const ok = async <T>(res: Response): Promise<T> => {
  if (!res.ok) return failed(res);
  return (await res.json()) as T;
};

const listAll = async <T>(apiKey: string, path: string, params: Record<string, string>): Promise<T[]> => {
  const rows: T[] = [];
  let after: string | null = null;
  do {
    const query = new URLSearchParams({ ...params, limit: "100", ...(after ? { after } : {}) });
    const page: { data: T[]; list_metadata?: { after?: string | null } } = await ok(await call(apiKey, "GET", `${path}?${query}`));
    rows.push(...page.data);
    after = page.list_metadata?.after ?? null;
  } while (after && rows.length < SETTINGS_LIST_CAP);
  return rows.slice(0, SETTINGS_LIST_CAP);
};

const profileOf = (u: WireProfile): WireProfile => ({
  id: u.id,
  email: u.email,
  email_verified: u.email_verified === true,
  first_name: u.first_name ?? null,
  last_name: u.last_name ?? null,
  profile_picture_url: u.profile_picture_url ?? null,
  created_at: u.created_at,
  updated_at: u.updated_at
});

export const getUser = async (apiKey: string, userId: string): Promise<WireProfile> =>
  profileOf(await ok<WireProfile>(await call(apiKey, "GET", `/user_management/users/${encodeURIComponent(userId)}`)));

export const updateUserName = async (
  apiKey: string,
  userId: string,
  firstName: string,
  lastName: string
): Promise<WireProfile> =>
  profileOf(
    await ok<WireProfile>(
      await call(apiKey, "PUT", `/user_management/users/${encodeURIComponent(userId)}`, {
        first_name: firstName,
        last_name: lastName
      })
    )
  );

export const findUserByEmail = async (apiKey: string, email: string): Promise<WireProfile | undefined> => {
  const query = new URLSearchParams({ email: email.trim().toLowerCase(), limit: "1" });
  const page = await ok<{ data: WireProfile[] }>(await call(apiKey, "GET", `/user_management/users?${query}`));
  const found = page.data[0];
  return found ? profileOf(found) : undefined;
};

export const deleteUser = async (apiKey: string, userId: string): Promise<void> => {
  const res = await call(apiKey, "DELETE", `/user_management/users/${encodeURIComponent(userId)}`);
  if (!res.ok && res.status !== 404) await failed(res);
};

export const listOrgMembers = async (apiKey: string, organizationId: string): Promise<OrgMember[]> => {
  const rows = await listAll<WireMembership & { user_id: string; status: string; created_at: string }>(
    apiKey,
    "/user_management/organization_memberships",
    { organization_id: organizationId, statuses: "active", order: "asc" }
  );
  return rows.map((m) => ({
    membershipId: m.id,
    userId: m.user_id,
    role: m.role?.slug ?? null,
    status: m.status,
    createdAt: m.created_at
  }));
};

export const deleteOrg = async (apiKey: string, organizationId: string): Promise<void> => {
  const res = await call(apiKey, "DELETE", `/organizations/${encodeURIComponent(organizationId)}`);
  if (!res.ok && res.status !== 404) await failed(res);
};
