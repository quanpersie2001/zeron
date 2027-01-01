import { SELF } from "cloudflare:test";
export interface TestUser {
  readonly userId: string;
  readonly orgId: string;
}

export const newUser = (prefix = "u"): TestUser => ({
  userId: `${prefix}-${crypto.randomUUID().slice(0, 8)}`,
  orgId: "org1"
});

export const userBearer = (u: TestUser) => `Bearer ${u.userId}@${u.orgId}`;

export const call = (
  method: string,
  path: string,
  bearer?: string,
  body?: unknown,
  headers: Record<string, string> = {}
) =>
  SELF.fetch(`https://edge.test${path}`, {
    method,
    headers: {
      ...(bearer ? { authorization: bearer } : {}),
      ...(body === undefined ? {} : { "content-type": "application/json" }),
      ...headers
    },
    body: body === undefined ? undefined : JSON.stringify(body)
  });
