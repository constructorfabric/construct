# The feedback-server image. Build it from the root of the repository:
#   docker build -f feedback-server/Dockerfile -t feedback-server .
# The base images are Docker Hub's official ones, from AWS's public mirror of them: the same
# digests, without Docker Hub's limits on anonymous pulls that CI runners hit.
FROM public.ecr.aws/docker/library/rust:1.98.1-bookworm AS build

# The toolkit's protobuf files need protoc 25 or later; Debian's is older. Keep this version the
# same as the protoc of .github/workflows/ci.yml and release.yml.
ARG PROTOC_VERSION=25.8
RUN apt-get update -qq \
    && apt-get install -y -qq --no-install-recommends unzip \
    && rm -rf /var/lib/apt/lists/* \
    && case "$(uname -m)" in \
         x86_64) arch=x86_64 ;; \
         aarch64) arch=aarch_64 ;; \
         *) echo "unsupported architecture $(uname -m)" >&2; exit 1 ;; \
       esac \
    && curl -fsSL -o /tmp/protoc.zip \
         "https://github.com/protocolbuffers/protobuf/releases/download/v${PROTOC_VERSION}/protoc-${PROTOC_VERSION}-linux-${arch}.zip" \
    && unzip -q /tmp/protoc.zip -d /usr/local \
    && rm /tmp/protoc.zip

WORKDIR /src
COPY . .
RUN cargo build --release --locked -p feedback-server

FROM public.ecr.aws/docker/library/debian:bookworm-slim

RUN apt-get update -qq \
    && apt-get install -y -qq --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --home-dir /app --shell /usr/sbin/nologin feedback

WORKDIR /app
COPY --from=build /src/target/release/feedback-server /usr/local/bin/feedback-server
COPY feedback-server/config.yaml /app/config.yaml

USER feedback
# config.yaml binds the loopback; in a container the port must listen on every interface.
ENV FEEDBACK_SERVER_CONFIG=/app/config.yaml \
    APP__GEARS__API_GATEWAY__CONFIG__BIND_ADDR=0.0.0.0:8080
# The Postgres address is APP__DATABASE__SERVERS__PG__DSN and the client token is
# FEEDBACK_SERVER_TOKEN; both come from the environment.
EXPOSE 8080
ENTRYPOINT ["feedback-server"]
