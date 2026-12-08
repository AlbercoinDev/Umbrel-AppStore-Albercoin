#!/usr/bin/env python3
"""Offline checks for the LocalSend Web Umbrel package."""

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


class PackageTests(unittest.TestCase):
    def setUp(self):
        self.manifest = (ROOT / "umbrel-app.yml").read_text()
        self.compose = (ROOT / "docker-compose.yml").read_text()
        self.dockerfile = (ROOT / "Dockerfile").read_text()

    def test_manifest(self):
        self.assertIn("id: albercoin-store-localsend-web", self.manifest)
        self.assertIn("port: 2195", self.manifest)
        self.assertIn("category: files", self.manifest)
        self.assertIn("manifestVersion: 1.1", self.manifest)
        self.assertIn("STORAGE_DOWNLOADS", self.manifest)
        self.assertIn("dataRoot: data", self.manifest)

    def test_app_proxy(self):
        self.assertIn("APP_HOST: albercoin-store-localsend-web_web_1", self.compose)
        self.assertIn("APP_PORT: 8080", self.compose)

    def test_protocol_network(self):
        self.assertIn("network_mode: host", self.compose)
        self.assertIn('"53317:53317"', self.compose)
        self.assertIn('"2196:2196"', self.compose)
        self.assertNotIn("docker.sock", self.compose)

    def test_images_are_pinned(self):
        images = re.findall(r"image:\s*(\S+)", self.compose)
        self.assertTrue(images)
        for image in images:
            self.assertRegex(
                image,
                r":[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.]+)?@sha256:[0-9a-f]{64}$",
                f"image is not pinned by tag+digest: {image}",
            )

    def test_storage(self):
        self.assertIn(
            "${UMBREL_ROOT}/data/storage/downloads:/downloads", self.compose
        )
        self.assertIn("LOCALSEND_DESTINATION=/data/received", self.compose)
        self.assertIn("LOCALSEND_HOSTNAME=${DEVICE_HOSTNAME:-umbrel}", self.compose)

    def test_version(self):
        self.assertIn('version: "0.1.4"', self.manifest)
        self.assertIn('VERSION: "0.1.4"', (ROOT.parent / ".github" / "workflows" / "localsend-web-image.yml").read_text())

    def test_dockerfile(self):
        self.assertIn("FROM rust:1.97.1-bookworm", self.dockerfile)
        self.assertIn("COPY frontend /srv", self.dockerfile)
        self.assertIn("cargo build --release --locked", self.dockerfile)

    def test_data_dir_committed(self):
        self.assertTrue((ROOT / "data" / ".gitkeep").is_file())


if __name__ == "__main__":
    unittest.main()
