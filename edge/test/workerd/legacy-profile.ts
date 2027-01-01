import { env, runInDurableObject } from "cloudflare:test";

// Existing installations can still have a username associated with a plugin signing key.
export const seedLegacyUsername = async (userId: string, username: string) => {
  const directory = env.USER_DIRECTORY!.get(env.USER_DIRECTORY!.idFromName("users1"));
  return runInDurableObject(directory, (_instance, state) => {
    const inserted = state.storage.sql.exec(
      "INSERT OR IGNORE INTO usernames(username, user_id, claimed_at) VALUES (?, ?, ?)",
      username, userId, Date.now()
    );
    return inserted.rowsWritten > 0;
  });
};
