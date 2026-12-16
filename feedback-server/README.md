# feedback-server

The service that keeps the feedback the Construct apps send. It is the Gears runtime (API gateway,
static authentication and authorization plugins) with one gear, `feedback`. The gear keeps the
feedback in a `feedback` table of Postgres (created by its migration when the service starts) and
takes it on one route; the gateway answers its health checks on port 8080.

## API

`POST /feedback/v1/feedback` is public: it needs no sign-in. The body is JSON:

| Field    | Type              | Rule                                                         |
| -------- | ----------------- | ------------------------------------------------------------ |
| `text`   | string            | required, not blank, at most 10000 characters                |
| `liked`  | boolean or `null` | optional                                                     |
| `name`   | string or `null`  | optional, trimmed (blank is no name), at most 200 characters |
| `source` | string            | required, `computer` or `phone`                              |

It answers `201` with `{"id": "<uuid>"}`, or `400` when a field breaks its rule, is missing or of the
wrong type, or the body is not JSON. A body over 128 KiB (`defaults.body_limit_bytes` in
`config.yaml`) is refused: with `413` when it declares its length (`Content-Length`), with `400` when it
arrives chunked. The route has no sign-in and the service sets no rate
limit: whatever fronts the service owns that.

The table is created by a migration when the service starts. The migration runner takes no lock, so
start one instance at a time on a new database.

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
export FEEDBACK_SERVER_TOKEN=$(openssl rand -hex 32)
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
`APP__<SECTION>__<KEY>` (for example `APP__GEARS__API_GATEWAY__CONFIG__BIND_ADDR=127.0.0.1:9000`).
`FEEDBACK_SERVER_TOKEN` is the token the static authentication plugin accepts.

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
`FEEDBACK_SERVER_TOKEN` for the token), and listens on port 8080:

```bash
docker compose -f feedback-server/docker-compose.yml up --build
```

The `feedback-server image` workflow builds it on pull requests that change the crate, and a push to
`main` publishes it to `ghcr.io/constructorfabric/construct/feedback-server` as `latest` and the commit sha.
