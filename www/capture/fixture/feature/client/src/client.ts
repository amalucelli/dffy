export interface ClientOptions {
  baseUrl: string;
  fetch?: typeof fetch;
  /** How many times a request turned away with 429 is sent again. */
  retries?: number;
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
    const url = new URL(path, this.options.baseUrl);
    for (let attempt = 0; ; attempt++) {
      const res = await this.fetch(url);
      if (res.status !== 429) {
        return res;
      }
      const wait = retryAfter(res);
      if (attempt >= (this.options.retries ?? 2)) {
        throw new RateLimited(wait);
      }
      await sleep(wait * 1000);
    }
  }
}

export function retryAfter(res: Response): number {
  const header = res.headers.get("Retry-After");
  return header === null ? 1 : Number(header);
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}
