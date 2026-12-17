// Use the same GitHub response that the download verifier checked.
import { readFileSync, writeFileSync } from "node:fs";
import { expectedAssets, normalizeReleases, REPO } from "../../website/scripts/releases.mjs";

const [, , metadata, tag, output] = process.argv;
const published = JSON.parse(readFileSync(metadata, "utf8"));
const [release] = normalizeReleases([published]);
if (!release || release.tag !== tag || !release.preview ||
    release.url !== `https://github.com/${REPO}/releases/tag/${tag}` ||
    release.assets.length !== Object.keys(expectedAssets).length ||
    release.assets.some(a => !Number.isSafeInteger(a.size) || a.size <= 0)) {
  throw new Error("Expected a published preview with a complete download catalog");
}

const catalog = JSON.parse(readFileSync(output, "utf8"));
const previous = catalog.releases.find(r => r.tag === tag);
if (JSON.stringify(previous) !== JSON.stringify(release)) {
  const releases = [release, ...catalog.releases.filter(r => r.tag !== tag)]
    .sort((a, b) => b.publishedAt.localeCompare(a.publishedAt));
  // Use a stable date so a retried publication produces the same tree.
  const checkedAt = [catalog.checkedAt, new Date(release.publishedAt).toISOString()].sort().pop();
  writeFileSync(output, JSON.stringify({checkedAt, releases}, null, 2) + "\n");
}
