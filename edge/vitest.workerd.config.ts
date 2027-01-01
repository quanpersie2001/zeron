import { kCurrentWorker } from "miniflare";
import { defineConfig } from "vitest/config";
import { cloudflareTest } from "@cloudflare/vitest-pool-workers";
import { createAdminReviewFake } from "./test/workerd/admin-review-fake.ts";
import { createBoatFake } from "./test/workerd/boat-fake.ts";
import { createWorkOsFake } from "./test/workerd/workos-fake.ts";

// Runtime-real test tier: runs inside actual workerd via
// @cloudflare/vitest-pool-workers, against a real SQLite-backed Durable
// Object, so platform limits like the ~2MB SQLITE_TOOBIG row cap (the
// 2026-08-05 whale sync freeze) are the runtime's own, not FakeSql constants.
// `npm run test:workerd`.
//
// loro-wasm does NOT work in this tier: the pool's test runner evaluates
// modules where wasm codegen is disallowed, while a real worker compiles the
// base64-inlined module at startup (deployed edge and `wrangler dev` are
// fine). loro-on-workerd coverage lives in the wrangler-dev scripts
// (scripts/whale-check.mjs, scripts/fold-check.mjs).
//
const outbound = () => {
  const boat = createBoatFake();
  const workos = createWorkOsFake();
  const adminReview = createAdminReviewFake();
  return (request: Parameters<typeof boat>[0]) => {
    const host = new URL(request.url).hostname;
    if (host === "api.workos.com") return workos(request);
    if (
      host === "api.github.com" ||
      host === "api.openai.com" ||
      host === "chatgpt.com" ||
      host === "auth.openai.com"
    ) {
      return adminReview(request);
    }
    return boat(request);
  };
};

export default defineConfig({
  plugins: [
    cloudflareTest({
      main: "./test/workerd/fixture.ts",
      miniflare: {
        compatibilityDate: "2026-07-01",
        compatibilityFlags: ["nodejs_compat"],
        d1Databases: ["ERRORS_DB"],
        r2Buckets: ["BLOBS", "RELEASES"],
        ratelimits: {
          ERROR_INGEST: { namespace_id: "2", simple: { limit: 60, period: 60 } }
        },
        durableObjects: {
          DEVICE_ROOMS: { className: "DeviceRoom", useSQLite: true },
          TEST_LOG: { className: "TestLogRoom", useSQLite: true },
          CHAT_ROOMS: { className: "ChatRoom", useSQLite: true },
          PREVIEW_ROOMS: { className: "PreviewRoom", useSQLite: true },
          REGISTRY_ROOMS: { className: "RegistryRoom", useSQLite: true },
          USER_DIRECTORY: { className: "UserDirectory", useSQLite: true },
          PR_REVIEWERS: { className: "PrReviewer", useSQLite: true }
        },
        workflows: {
          ACCOUNT_PURGE: { name: "test-account-purge", className: "AccountPurgeWorkflow" }
        },
        serviceBindings: {
          VAULT: { name: kCurrentWorker, entrypoint: "VaultStub" }
        },
        bindings: {
          AUTH_MODE: "dev",
          WORKOS_CLIENT_ID: "test-only",
          BOAT_API_KEY: "test-boat-key",
          BOAT_API_BASE: "https://boat.test/api/v1",
          ADMIN_TOKEN: "test-admin-token",
          WORKOS_WEBHOOK_SECRET: "workos_whsec_test",
        },
        outboundService: outbound()
      }
    })
  ],
  resolve: {
    // Mirror wrangler.jsonc: workerd cannot fetch loro's WASM by URL; the
    // base64 entry inlines it.
    alias: { "loro-crdt": "loro-crdt/base64" }
  },
  test: {
    include: ["test/workerd/**/*.test.ts"],
    testTimeout: 30_000
  }
});
