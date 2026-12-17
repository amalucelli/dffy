export interface ClientOptions {
  baseUrl: string;
  fetch?: typeof fetch;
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
    const res = await this.fetch(new URL(path, this.options.baseUrl));
    if (res.status === 429) {
      throw new RateLimited(retryAfter(res));
    }
    return res;
  }
}

export function retryAfter(res: Response): number {
  const header = res.headers.get("Retry-After");
  return header === null ? 1 : Number(header);
}
