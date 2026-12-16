# feedback-server

The service that keeps the feedback the Construct apps send. It is the Gears runtime (API gateway,
static authentication and authorization plugins) with one gear, `feedback`. For now the gear has no
routes and no tables; the gateway answers its health checks on port 8080.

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

The test that starts the service needs Postgres, so it is ignored by default:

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
