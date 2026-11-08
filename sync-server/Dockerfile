# Build from the repository root:
#   docker build -f sync-server/Dockerfile -t lectern-sync .
#   docker run -d --name lectern-sync -p 8787:8787 \
#     -e LECTERN_TOKEN="$(openssl rand -hex 24)" -v lectern-data:/data lectern-sync
FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml ./
COPY Cargo.lock* ./
COPY proto ./proto
COPY sync-server ./sync-server
# The root workspace also lists the Tauri app; drop it so only the server builds.
RUN sed -i 's#^members = .*#members = ["sync-server", "proto"]#' Cargo.toml \
 && cargo build --release -p lectern-sync-server

FROM debian:bookworm-slim
RUN useradd --system --uid 10001 --home /data lectern \
 && mkdir -p /data && chown lectern /data
COPY --from=build /src/target/release/lectern-sync-server /usr/local/bin/lectern-sync-server
USER lectern
ENV LECTERN_DATA=/data LECTERN_ADDR=0.0.0.0:8787
VOLUME /data
EXPOSE 8787
CMD ["lectern-sync-server"]
