# limiter

A rate limiter that sits in front of an HTTP service. Each client gets a
number of requests in any window of time, and the rest are turned away
with `429 Too Many Requests` and a `Retry-After` header.

```mermaid
flowchart TD
    C[Client] --> M{Middleware}
    M -->|allowed| A[App]
    M -->|429| C
    M --> S[(Store)]
    M -->|counts| R[Reporter]
    R -->|each minute| X[(Metrics)]
```

## Running it

```sh
go run ./cmd/limiter --limit 100 --window 1m
```

Behind a proxy, each client is told apart by `X-Forwarded-For`.

`ratectl` talks to a running server:

```sh
ratectl status
ratectl usage 10.0.0.7
ratectl reset 10.0.0.7
```

## Limits

| Flag | Default | Means |
|---|---|---|
| `--limit` | 100 | Requests a client may make in a window |
| `--window` | 1m | How long a window lasts |
