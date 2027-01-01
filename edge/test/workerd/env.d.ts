/// <reference types="@cloudflare/vitest-pool-workers" />

declare module "cloudflare:test" {
  interface ProvidedEnv {
    DEVICE_ROOMS: DurableObjectNamespace;
    TEST_LOG: DurableObjectNamespace;
    CHAT_ROOMS: DurableObjectNamespace;
    PREVIEW_ROOMS: DurableObjectNamespace;
    REGISTRY_ROOMS: DurableObjectNamespace;
    USER_DIRECTORY?: DurableObjectNamespace<import("../../src/user-directory").UserDirectory>;
    ACCOUNT_PURGE: Workflow;
    VAULT: { calls(): Promise<{ method: string; args: unknown[] }[]> };
    BLOBS: R2Bucket;
    RELEASES: R2Bucket;
    ERRORS_DB: D1Database;
    AUTH_MODE: string;
    ADMIN_TOKEN: string;
    ADMIN_ACCESS?: string;
    ZERON_SUPERADMIN?: string;
    ADMIN_SESSION_SECRET?: string;
    WORKOS_API_KEY?: string;
    RUNNER_JWT_PUBLIC_KEY: string;
    RUNNER_JWT_PRIVATE_KEY: string;
  }
}
