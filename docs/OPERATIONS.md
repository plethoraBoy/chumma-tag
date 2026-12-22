# Operations

What every ChummaTag service exposes, what it deliberately never exposes, and
what to alert on.

## Health

Every service (and the API gateway) serves:

| Endpoint | Meaning |
|---|---|
| `GET /healthz` | Liveness. The process is up; no dependency is checked. |
| `GET /readyz` | Readiness. Runs `SELECT 1` against PostgreSQL (and checks the shared rate-limit store when the gateway is configured with `REDIS_URL`); returns 503 when a dependency is unreachable. |

Point orchestrator liveness probes at `/healthz` and readiness probes at
`/readyz`. A failing `/readyz` means "do not send traffic", not "restart".

## Metrics

Every service exposes `GET /metrics` in the Prometheus text format, added by
the shared `chummatag_observability::serve` bootstrap:

| Metric | Type | Meaning |
|---|---|---|
| `chummatag_http_requests_total` | counter | Requests handled since start. |
| `chummatag_http_client_errors_total` | counter | Responses with a 4xx status. |
| `chummatag_http_server_errors_total` | counter | Responses with a 5xx status. |
| `chummatag_http_in_flight` | gauge | Requests currently being handled. |
| `chummatag_http_request_seconds_sum` / `_count` | summary | Time spent handling requests. |

All series carry a `service` label. The metrics are aggregates only: request
paths, query strings, headers, bodies, tokens and message content are never
recorded. Scraping `/metrics` does not count itself.

The scrape and alerting stack is deployment-specific; see the suggested rules
below for a starting point.

## Logging

- Structured JSON via `tracing`, level from `LOG_LEVEL`.
- Never log tokens, OTP codes, passwords, encryption keys, message content or
  full phone numbers. Errors carry codes and ids, not payloads.

## Suggested alerts

| Alert | Condition |
|---|---|
| Service down | `/healthz` failing for 2 minutes |
| Database unreachable | `/readyz` failing for 2 minutes |
| Elevated 5xx | `rate(chummatag_http_server_errors_total[5m]) > 0` on user-facing services |
| Latency regression | p95 from the request-seconds summary over the SLO |
| Push backlog | notification outbox rows pending older than 15 minutes |
| Push failures | delivery failures repeating (dead tokens are revoked automatically) |
| Overdue check-ins | safety check-ins past `expected_by` (they are already flagged `overdue` in data) |

## Shutdown

Services handle SIGINT/SIGTERM gracefully: the listener stops accepting,
in-flight requests finish, then the process exits. Give pods/containers a
grace period (30s is plenty for the current workloads).

## Recovery

- Admin lockout or lost authenticator: see `docs/AUTH.md` (offline
  `reset-mfa`).
- Account data: deletion runs per-service erasure with acks and retries; see
  `docs/PRIVACY_RETENTION.md` for retention and backup caveats.
