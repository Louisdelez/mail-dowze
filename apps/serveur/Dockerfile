# Image du serveur de dmail.dowze.ch. À construire depuis la racine du dépôt :
#   docker build -f apps/serveur/Dockerfile -t delez/mail-dowze:<commit> .
# --- Compilation ---
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY apps/serveur/Cargo.toml apps/serveur/Cargo.lock ./
COPY apps/serveur/src ./src
COPY apps/serveur/migrations ./migrations
ARG CARGO_BUILD_JOBS=4
RUN cargo build --release --locked

# --- Exécution ---
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 maildowze
WORKDIR /app
COPY --from=build /src/target/release/mail-dowze-serveur /usr/local/bin/mail-dowze-serveur
COPY apps/serveur/site ./site
# L'app web du téléphone est la même que celle servie par l'ordinateur sur le Wi-Fi.
COPY crates/bridge/src/web ./app
ENV BIND=0.0.0.0:8080 SITE_DIR=/app/site APP_DIR=/app/app
USER maildowze
EXPOSE 8080
CMD ["mail-dowze-serveur"]
