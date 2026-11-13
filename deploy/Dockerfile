# Build from the repository root:
#   docker build -f deploy/Dockerfile -t lectern-server .
# Run with deploy/compose.prod.yaml, or see docs/building.md for the env vars.
FROM rust:1-bookworm AS build
WORKDIR /src
# The server is its own Cargo workspace (with its own Cargo.lock) and needs only crates/.
COPY crates ./crates
RUN cd crates/server && cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home /data lectern && mkdir -p /data && chown lectern /data
COPY --from=build /src/crates/server/target/release/lectern-server /usr/local/bin/lectern-server
USER lectern
ENV LECTERN_DATA=/data LECTERN_ADDR=0.0.0.0:8787
VOLUME /data
EXPOSE 8787
CMD ["lectern-server"]
