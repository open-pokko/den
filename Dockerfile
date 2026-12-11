FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked && mkdir /notes

# Nothing but the program: no shell, no system to keep up to date.
FROM scratch
COPY --from=build /src/target/release/pokko-den /pokko-den
COPY --from=build --chown=1000:1000 /notes /notes
USER 1000:1000
ENV DEN_DIR=/notes DEN_LISTEN=0.0.0.0:7777
EXPOSE 7777
VOLUME /notes
ENTRYPOINT ["/pokko-den"]
