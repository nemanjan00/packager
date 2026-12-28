# syntax=docker/dockerfile:1
FROM node:26-slim AS web
WORKDIR /web
RUN npm install -g --force yarn@1
COPY web/package.json web/yarn.lock ./
RUN yarn install --frozen-lockfile
COPY web/ ./
RUN yarn build

FROM rust:1-slim-trixie AS build
WORKDIR /src
RUN apt-get update && apt-get install -y --no-install-recommends cmake make g++ perl
COPY Cargo.toml Cargo.lock ./
# Compile the dependencies on their own, so source edits rebuild quickly.
RUN mkdir src && echo 'fn main() {}' > src/main.rs && cargo build --release --locked && rm -r src
COPY builders.yaml overrides.yaml ./
COPY packages ./packages
COPY web/routes.json ./web/routes.json
COPY --from=web /web/dist ./web/dist
COPY src ./src
RUN touch src/main.rs && cargo build --release --locked

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates git && rm -rf /var/lib/apt/lists/*
COPY --from=docker:29-cli /usr/local/bin/docker /usr/local/bin/docker
COPY --from=docker:29-cli /usr/local/libexec/docker/cli-plugins/docker-buildx /usr/local/libexec/docker/cli-plugins/docker-buildx
COPY --from=build /src/target/release/packager /usr/local/bin/packager
ENV PACKAGER_DATA=/data PACKAGER_LISTEN=0.0.0.0:8080
VOLUME /data
EXPOSE 8080
HEALTHCHECK --interval=30s --start-period=30s CMD ["bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/8080"]
CMD ["packager", "serve"]
