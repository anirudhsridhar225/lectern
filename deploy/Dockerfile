# Build from the repository root:
#   docker build -f deploy/Dockerfile -t lectern-server .
# Run with deploy/compose.prod.yaml, or see docs/building.md for the env vars.
FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
# The workspace also lists the Tauri app; build only the server crates.
RUN sed -i 's#^members = .*#members = ["crates/*"]#' Cargo.toml \
 && cargo build --release -p lectern-server

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home /data lectern && mkdir -p /data && chown lectern /data
COPY --from=build /src/target/release/lectern-server /usr/local/bin/lectern-server
USER lectern
ENV LECTERN_DATA=/data LECTERN_ADDR=0.0.0.0:8787
VOLUME /data
EXPOSE 8787
CMD ["lectern-server"]
