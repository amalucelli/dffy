# limiter

A rate limiter that sits in front of an HTTP service. Each customer gets
the number of requests per window that their plan allows, and the rest are
turned away with `429 Too Many Requests` and a `Retry-After` header.

```mermaid
flowchart TD
    C[Client] --> M{Middleware}
    M -->|who is it| P[(Plans)]
    M -->|allowed| A[App]
    M -->|429| C
    M --> S[(Store)]
```

## Running it

```sh
go run ./cmd/limiter --plans plans.json --window 1m
```

`ratectl` talks to a running server:

```sh
ratectl status
ratectl reset 10.0.0.7
```

## Plans

`plans.json` has each plan's limit, and the customers by their API key:

| Plan | Requests in a window |
|---|---|
| `free` | 100 |
| `team` | 1,000 |
| `business` | 10,000 |

A client sends its key as `X-Api-Key`. Without one it's on the free plan.
The server reads the file again every minute.

## Limits

| Flag | Default | Means |
|---|---|---|
| `--plans` | plans.json | The plans, and who is on which |
| `--window` | 1m | How long a window lasts |
