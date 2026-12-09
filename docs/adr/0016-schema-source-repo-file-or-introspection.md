# ADR-0016: Schema source — Inbox's committed SDL file or live introspection

- **Status:** accepted (amends ADR-0003, "Schema by introspection")
- **Date:** 2026-12-09
- **Author:** Paweł Podolak

## Context

ADR-0003 takes the GraphQL schema only from live introspection, which needs a
signed-in session. Sign-in is blocked on authentik settings, so no operation
could be written and type-checked. Inbox commits its generated schema as SDL
in its own repository, and the web and mobile apps keep their operations next
to it; that is enough to write outpost's operations against the real types.

## Decision

- `outpost debug schema` takes the schema from one of two sources:
  - `--from <file.graphql>`: a local SDL file, e.g. Inbox's committed schema
    in a read-only checkout. outpost never writes to that checkout and never
    depends on it at build or run time;
  - no `--from`: live introspection with the profile's session (as before).
- Both sources go through the same pruning: the committed
  `graphql/schema.graphql` holds only the types reachable from the root
  fields that `graphql/*.graphql` operations use, without descriptions or
  directives. Introspection results are first printed as SDL, so there is one
  pruner and one committed format (SDL instead of the JSON in ADR-0003).
- Live introspection remains the drift check against the deployed server
  before a release: the committed file regenerated from introspection must
  match the one generated from the repository file, or the difference is
  investigated.

## Alternatives considered

| Option | Pros | Cons |
|--------|------|------|
| Repo file or introspection (chosen) | Operations written and type-checked now; one pruner | The repo file can be ahead of or behind what is deployed |
| Introspection only (ADR-0003) | Always what is deployed | Nothing compiles until sign-in works |
| Commit the full SDL | Simplest | Publishes the whole internal API in a public repository |

## Consequences

- `graphql/schema.json` from ADR-0003 is replaced by `graphql/schema.graphql`.
- A deployed server older than the repository can reject a field the build
  accepted; tolerant handling of GraphQL errors (ADR-0003) and the release
  drift check cover it.
