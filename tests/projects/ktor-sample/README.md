# ktor-sample

A Ktor HTTP service built by Kargo: a task resource over JSON, a health
endpoint, one shared error shape, and tests that run the real application
module.

## What it exercises

| Area | How |
|---|---|
| `[build-config]` | `ServiceConfig` reads `APPLICATION_NAME`, `VERSION_NAME` and the `DEFAULT_*` fields out of the generated `BuildConfig`, with the environment overriding them |
| kotlinx-serialization | `@Serializable` models; Kargo applies the compiler plugin itself once a `kotlinx-serialization` artifact is in the lockfile |
| Resources | `logback.xml` is packaged into the jar and picked up by SLF4J at runtime |
| `kargo run -- <args>` | `--self-check` boots Netty on an ephemeral port, probes the service with the JDK's HTTP client, and exits non-zero if a route failed |
| `kargo test` | `testApplication` installs the same `Application.module` that `main` does, so routing, content negotiation and status pages are all under test |

## Layout

```
src/main/kotlin/com/example/
  Application.kt        entry point and module wiring
  SelfCheck.kt          startup smoke test over a real socket
  config/               ServiceConfig, from BuildConfig and the environment
  model/                Task, the request bodies, the response shapes
  plugins/              ContentNegotiation, CallLogging, StatusPages
  repository/           the storage seam, with an in-memory implementation
  routes/               /health and /api/tasks
  service/              validation, not-found, id and timestamp stamping
```

## Driving it

```bash
kargo build
kargo run -- --self-check     # boot, probe /health and /api/tasks, exit
kargo run                     # serve on $PORT (default 8080) until stopped
kargo test
kargo tree --why kotlin-stdlib
kargo audit
```

Against a running server:

```bash
curl localhost:8080/health
curl -X POST localhost:8080/api/tasks -H 'content-type: application/json' -d '{"title":"write the manifest"}'
curl localhost:8080/api/tasks
curl -X PATCH localhost:8080/api/tasks/<id> -H 'content-type: application/json' -d '{"done":true}'
curl -X DELETE localhost:8080/api/tasks/<id>
```

## Known rough edges

Two manifest entries are workarounds, both commented where they sit:
`logback-core` because resolution drops a dependency whose version lives in a
parent POM ([#179](https://github.com/dejanradmanovic/kargo/issues/179)), and
the pinned `kotlin-stdlib`/`kotlin-reflect` pair because mediation otherwise
settles them on versions that do not run together
([#181](https://github.com/dejanradmanovic/kargo/issues/181)).

`kargo check` fails here with `unresolved reference 'BuildConfig'`: the check
path does not generate the sources the build does
([#180](https://github.com/dejanradmanovic/kargo/issues/180)). Use `kargo build`.
