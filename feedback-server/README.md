# feedback-server

The service that keeps the feedback the Construct apps send. It is the Gears runtime (API gateway,
static authentication and authorization plugins) with one gear, `feedback`. The gear keeps the
feedback in a `feedback` table of Postgres (created by its migration when the service starts) and
takes it on one route, lists it and gives back a screenshot on others (for admins); the gateway answers its health checks on port 8080.

## API

`POST /feedback/v1/feedback` is public: it needs no sign-in. The body is JSON:

| Field         | Type              | Rule                                                                                                                                                                   |
| ------------- | ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `text`        | string            | not blank, at most 10000 characters; may be blank or absent when `liked` is set (kept as empty)                                                                        |
| `liked`       | boolean or `null` | optional                                                                                                                                                               |
| `name`        | string or `null`  | optional, trimmed (blank is no name), at most 200 characters                                                                                                           |
| `source`      | string            | required, `computer` or `phone`                                                                                                                                        |
| `screenshot`  | string or `null`  | optional, a PNG in standard padded base64, at most 10 MiB decoded; blank counts as none                                                                                |
| `email`       | string or `null`  | optional, where the person may be reached, sent only when they agreed to it; trimmed, blank counts as none, an address like `name@example.com`, at most 254 characters |
| `app_version` | string or `null`  | optional, the app that sent it, e.g. `Construct 0.1.1 (261217.1)`; trimmed, blank counts as none, at most 64 characters                                                |
| `system`      | string or `null`  | optional, the system it ran on, e.g. `macOS 15.2`; trimmed, blank counts as none, at most 64 characters                                                                |
| `page`        | string or `null`  | optional, the page the person was on, e.g. `Settings`; trimmed, blank counts as none, at most 64 characters                                                            |

It answers `201` with `{"id": "<uuid>"}`, or `400` when a field breaks its rule, is missing or of the
wrong type, or the body is not JSON, or the screenshot is not base64, not a PNG or over 10 MiB. A
body over 16 MiB (`defaults.body_limit_bytes` in `config.yaml`, enough for 10 MiB in base64) is
refused: with `413` when it declares its length (`Content-Length`), with `400` when it arrives
chunked. The route has no sign-in and the service sets no rate
limit: whatever fronts the service owns that.

`GET /feedback/v1/feedback` lists the feedback, newest first, in pages. It is for admins: it needs
`Authorization: Bearer <token>` with an admin token, and answers `401` to a request with none or with any
other token. Each item has `id`, `text`, `liked`, `name`, `source`, `created_at`, `email`, `app_version`,
`system` and `page` (`null` when not sent; the screenshot
is not in the list; see below). The query takes:

| Parameter  | What it does                                                                                                                                             |
| ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `$filter`  | an OData filter on `created_at`, `name`, `liked`, `source` (and `id`), e.g. `source eq 'phone' and liked eq true and created_at ge 2026-01-01T00:00:00Z` |
| `$orderby` | `id`, `created_at` or `source`, e.g. `created_at asc`; the default is `created_at desc`                                                                  |
| `limit`    | feedback per page: 25 by default, 200 at most                                                                                                            |
| `cursor`   | `page_info.next_cursor` of the page before, with the same `$filter`                                                                                      |

`GET /feedback/v1/feedback/{id}/screenshot` needs an admin token too. It gives
the screenshot kept with the feedback as `image/png`, or `404` when there is none or no such feedback.

The table is created by a migration when the service starts. The migration runner takes no lock, so
start one instance at a time on a new database.

## Retention

The service removes old data itself; there is no route that deletes. A cleanup runs when the service starts and
then every hour. The periods are days since the feedback was sent, under `gears.feedback.config` in `config.yaml`:

| Key                     | Default | What the cleanup does after it                                            |
| ----------------------- | ------- | ------------------------------------------------------------------------- |
| `screenshot_days`       | 90      | removes the screenshot (its route answers `404`), keeps the rest          |
| `contact_days`          | 365     | removes `name` and `email` (the list gives `null`), keeps the rest        |
| `feedback_days`         | 0       | deletes the whole feedback                                                |
| `cleanup_interval_secs` | 3600    | not a period: the seconds between two cleanups, from 1 to 86400 (one day) |

`0` days means no limit. What a cleanup removed cannot be restored, so check a shorter period before setting it. The
log says how many feedbacks a cleanup changed, never what they held.

```bash
curl -G http://localhost:8080/feedback/v1/feedback \
  -H "Authorization: Bearer $FEEDBACK_ADMIN_TOKEN" \
  --data-urlencode "\$filter=source eq 'phone' and liked eq true" \
  --data-urlencode 'limit=10'
```

```bash
curl -X POST http://localhost:8080/feedback/v1/feedback \
  -H 'Content-Type: application/json' \
  -d '{"text": "Love the menu bar", "liked": true, "source": "computer"}'
```

It runs on Linux and macOS.

## Run it

Start Postgres, then the service, from the root of the repository:

```bash
docker compose -f feedback-server/docker-compose.yml up -d --wait
export FEEDBACK_ADMIN_TOKEN=$(openssl rand -hex 32)
cargo run -p feedback-server
```

Check it:

```bash
curl http://localhost:8080/healthz
```

If port 5432 is taken, start Postgres with `FEEDBACK_POSTGRES_PORT=5433 docker compose ... up` and point the
service at it with `APP__DATABASE__SERVERS__PG__DSN=postgres://feedback:feedback@127.0.0.1:5433/feedback`.
`docker compose -f feedback-server/docker-compose.yml down -v` stops Postgres and removes its data.

## Configuration

The service reads `feedback-server/config.yaml`, or the file named by its first argument or by
`FEEDBACK_SERVER_CONFIG`. Every value can be overridden from the environment as
`APP__<SECTION>__<KEY>` (for example `APP__GEARS__API_GATEWAY__CONFIG__BIND_ADDR=127.0.0.1:9000`, or
`APP__GEARS__FEEDBACK__CONFIG__SCREENSHOT_DAYS=30`).
`FEEDBACK_ADMIN_TOKEN` is the admin token: the static authentication plugin runs in `static_tokens` mode and
accepts only the tokens listed in `config.yaml` (it never accepts just any token). Give each further admin an entry of their own with its own variable.

## Test

The tests that start the service need Postgres, so they are ignored by default:

```bash
docker compose -f feedback-server/docker-compose.yml up -d --wait
cargo test --locked -p feedback-server -- --ignored
```

Set `FEEDBACK_TEST_DATABASE_URL` to use another Postgres.

## Image

`feedback-server/Dockerfile` builds a release image from the root of the repository. The image reads
its configuration from the environment (`APP__DATABASE__SERVERS__PG__DSN` for the Postgres address,
`FEEDBACK_ADMIN_TOKEN` for the token), and listens on port 8080:

```bash
docker compose -f feedback-server/docker-compose.yml up --build
```

The `feedback-server image` workflow builds it on pull requests that change the crate, and a push to
`main` publishes it to `ghcr.io/constructorfabric/construct/feedback-server` as `latest` and the commit sha.

## Production

The service runs at `https://feedback.cfabric.org` on its own VM. `deploy/` holds its Docker Compose files:
copy `deploy/.env.example` to `deploy/.env`, fill it in, and never commit `.env`.
