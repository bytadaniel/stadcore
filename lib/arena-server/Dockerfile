FROM rust:1-bookworm AS build
WORKDIR /workspace
COPY lib/arena-server ./lib/arena-server
RUN cargo build --release --manifest-path lib/arena-server/Cargo.toml

FROM debian:bookworm-slim
WORKDIR /app
COPY --from=build /workspace/lib/arena-server/target/release/arena-server /usr/local/bin/arena-server
ENV ARENA_BIND=0.0.0.0:8080
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/arena-server"]
