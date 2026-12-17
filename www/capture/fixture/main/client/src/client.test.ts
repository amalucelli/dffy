import { describe, expect, it } from "vitest";
import { Client, RateLimited } from "./client";

function respond(status: number, headers: Record<string, string> = {}) {
  return async () => new Response(null, { status, headers });
}

describe("Client", () => {
  it("returns the response under the limit", async () => {
    const client = new Client({ baseUrl: "http://x", fetch: respond(200) });
    expect((await client.get("/")).status).toBe(200);
  });

  it("throws RateLimited with the server's wait", async () => {
    const fetch = respond(429, { "Retry-After": "7" });
    const client = new Client({ baseUrl: "http://x", fetch });
    await expect(client.get("/")).rejects.toEqual(new RateLimited(7));
  });
});
