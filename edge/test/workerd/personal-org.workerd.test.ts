import { env } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { handleAuthRoute } from "../../src/auth-routes";
import type { Env } from "../../src/env";

const edgeEnv = { ...(env as unknown as Env), WORKOS_API_KEY: "sk_test" };

const newId = (prefix: string) => `${prefix}_${crypto.randomUUID().replaceAll("-", "").slice(0, 16)}`;

const workosControl = (path: "__users" | "__memberships", body: unknown) =>
  fetch(`https://api.workos.com/${path}`, { method: "POST", body: JSON.stringify(body) }).then(
    (r) => r.json() as Promise<Record<string, string>>
  );

interface WorkOsState {
  orgs: { id: string; name: string }[];
  memberships: { user_id: string; organization_id: string; role: string }[];
}
const workos = async (): Promise<WorkOsState> => (await fetch("https://api.workos.com/__state")).json();

const exchange = async (userId: string) => {
  const url = new URL("https://edge.test/auth/exchange");
  const res = (await handleAuthRoute(
    new Request(url, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: `code:${userId}` })
    }),
    edgeEnv,
    url
  ))!;
  return { status: res.status, body: (await res.json()) as { accessToken?: string; refreshToken?: string } };
};

describe("POST /auth/exchange: automatic personal workspace provisioning", () => {
  it("creates a personal org for a new user and scopes the returned token to it", async () => {
    const userId = newId("user");
    await workosControl("__users", { id: userId, email: `${userId}@example.net`, first_name: "Ada" });

    const first = await exchange(userId);
    expect(first.status).toBe(200);
    expect(first.body.accessToken).toMatch(new RegExp(`^${userId}@org_`));
    const orgId = first.body.accessToken!.split("@")[1]!;

    const second = await exchange(userId);
    expect(second.status).toBe(200);
    expect(second.body.accessToken).toBe(`${userId}@${orgId}`);

    const memberships = (await workos()).memberships.filter((m) => m.user_id === userId);
    expect(memberships.map((m) => m.organization_id)).toEqual([orgId]);
  });

  it("reuses an existing org for an established account without creating another", async () => {
    const userId = newId("user");
    const existingOrg = newId("org");
    await workosControl("__users", { id: userId, email: `${userId}@example.net` });
    await workosControl("__memberships", { user_id: userId, organization_id: existingOrg, role: "member" });

    const res = await exchange(userId);
    expect(res.status).toBe(200);
    expect(res.body.accessToken).toBe(`${userId}@${existingOrg}`);

    const memberships = (await workos()).memberships.filter((m) => m.user_id === userId);
    expect(memberships.map((m) => m.organization_id)).toEqual([existingOrg]);
  });

  it("prefers an admin org when an established account belongs to multiple orgs", async () => {
    const userId = newId("user");
    const memberOrg = newId("org");
    const adminOrg = newId("org");
    await workosControl("__users", { id: userId, email: `${userId}@example.net` });
    await workosControl("__memberships", { user_id: userId, organization_id: memberOrg, role: "member" });
    await workosControl("__memberships", { user_id: userId, organization_id: adminOrg, role: "admin" });

    const res = await exchange(userId);
    expect(res.status).toBe(200);
    expect(res.body.accessToken).toBe(`${userId}@${adminOrg}`);
  });
});
