export interface ClientOptions {
  baseUrl: string;
  fetch?: typeof fetch;
  /** Says which customer is asking. Without it, requests count as free. */
  apiKey?: string;
  /** Called after each answer that leaves under a tenth of the plan's requests. */
  onLow?: (left: number, limit: number) => void;
}

export class RateLimited extends Error {
  constructor(public readonly retryAfter: number) {
    super(`rate limited; retry in ${retryAfter}s`);
  }
}

export class Client {
  private readonly fetch: typeof fetch;

  constructor(private readonly options: ClientOptions) {
    this.fetch = options.fetch ?? globalThis.fetch;
  }

  async get(path: string): Promise<Response> {
    const { apiKey, baseUrl, onLow } = this.options;
    const headers: Record<string, string> = apiKey ? { "X-Api-Key": apiKey } : {};
    const res = await this.fetch(new URL(path, baseUrl), { headers });
    if (res.status === 429) {
      throw new RateLimited(retryAfter(res));
    }
    const { left, limit } = remaining(res);
    if (left < limit / 10) {
      onLow?.(left, limit);
    }
    return res;
  }
}

export function retryAfter(res: Response): number {
  const header = res.headers.get("Retry-After");
  return header === null ? 1 : Number(header);
}

/** What the plan allows, and what's left of it. An older server says neither. */
function remaining(res: Response): { left: number; limit: number } {
  const limit = Number(res.headers.get("RateLimit-Limit") ?? 0);
  const left = Number(res.headers.get("RateLimit-Remaining") ?? limit);
  return { left, limit };
}
