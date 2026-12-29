FROM alpine:3.20
RUN apk add --no-cache docker-cli docker-cli-compose nodejs
COPY server.mjs verify.mjs serialize.mjs /app/
# Root on purpose: the receiver redeploys through the host's Docker socket, and access to that socket is root on the
# host whatever user runs here.
# nosemgrep: dockerfile.security.missing-user.missing-user
CMD ["node", "/app/server.mjs"]
