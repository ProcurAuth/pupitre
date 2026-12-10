# Page image: Node 22, Chromium, the OpenSSH client and Python 3 (for the command checks) from Debian trixie.
# The digest pins the base image. The image is local. Never push it to a registry.
# scripts/page.sh builds it as pupitre-page:<first 12 hex of the SHA-256 of this file>.
FROM node:22-trixie-slim@sha256:68c76cfad89921b927eae28ba21407475e29d0ce450afcdbe70c1532db042b64
RUN apt-get update \
 && apt-get install --yes --no-install-recommends chromium openssh-client python3 fonts-liberation fonts-dejavu-core \
 && rm -rf /var/lib/apt/lists/*
ENV PUPITRE_CHROMIUM=/usr/bin/chromium
WORKDIR /work
