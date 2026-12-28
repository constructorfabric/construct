FROM alpine:3.20
RUN apk add --no-cache docker-cli docker-cli-compose nodejs
COPY server.mjs verify.mjs serialize.mjs /app/
CMD ["node", "/app/server.mjs"]
