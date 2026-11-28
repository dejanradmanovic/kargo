# kargo-maven

The Maven repository protocol: POM parsing, `maven-metadata.xml`, artifact download, checksums,
auth, publishing. See the root `CLAUDE.md` for workspace-wide rules.

These rules also govern resolution-side behavior in `kargo-resolver`.

## Checksum Verification

- Always verify SHA-256 (preferred) or SHA-1 on downloaded artifacts.
- Never skip verification, including in development mode.
- If checksum files are absent from the repository, log a warning but don't fail.

## HTTP Error Handling

- Retry transient failures (429, 502, 503, 504) with exponential backoff.
- Respect `Retry-After` headers.
- Give clear messages for 401 (auth required) and 404 (artifact not found).
- Timeouts: 30s connect, 120s transfer.

## Caching

- Cache aggressively — once a release artifact is downloaded and verified it should never be
  re-fetched.
- SNAPSHOT versions must check for updates on every build unless `--offline`.
- Use `maven-metadata.xml` timestamps to decide whether a SNAPSHOT needs updating.
- Local cache layout mirrors the remote repository layout: `{groupId}/{artifactId}/{version}/`.

## POM Parsing

- Support full POM inheritance (parent POM resolution).
- Interpolate `${project.version}`, `${project.groupId}`, and custom properties.
- Handle `<dependencyManagement>` and BOM imports (`<scope>import</scope>`).
- Respect `<exclusions>` in dependency declarations.
- Treat `<optional>true</optional>` as "do not pull transitives".

## Gradle Module Metadata

- When a `.module` file sits alongside a POM, prefer it for variant-aware resolution. This is
  critical for KMP artifacts, which publish platform-specific variants.
- Fall back to the POM if `.module` parsing fails.

## Version Handling

- Support Maven version ranges, e.g. `[1.0,2.0)`.
- Respect `<release>` and `<latest>` in `maven-metadata.xml`.
- SNAPSHOT versions resolve via timestamped artifacts in version-level metadata.
