# Marko for Zed

[Marko](https://markojs.com/) language support for [Zed](https://zed.dev):
syntax highlighting, embedded-language injections (TypeScript/CSS/SCSS),
bracket matching, outline, the
[Marko language server](https://github.com/marko-js/language-server), and
TypeScript inside templates.

## TypeScript in templates

TypeScript 7.1 reads `.marko` files through a content mapper named in the
project's `tsconfig.json`; this extension runs TypeScript's language server
(`tsc --lsp`) for templates. Set the project up as described in
[`@marko/language-tools`](https://github.com/marko-js/language-server/tree/main/packages/language-tools#type-checking-marko-with-typescript):

```sh
npm install --save-dev typescript @marko/language-tools
```

```jsonc
// tsconfig.json
{
  "contentMappers": [
    { "package": "@marko/language-tools", "extensions": [".marko"] },
  ],
}
```

**Upgrading from 0.2:** without this setup, templates no longer get types, and
`.ts` files no longer see the types of the templates they import. To stay on 0.2
until a project is ready, choose it with "Install Another Version" in Zed's
extensions page, or set `"auto_update_extensions": { "marko": false }` before
updating.

The extension runs the project's own
[tsrs](https://github.com/oxc-project/tsrs), or else its TypeScript, when the
root `package.json` lists a range that starts at 7.1 or later (`^7.1.0`, not
`^7`) and it's installed in the `node_modules` beside it. Otherwise it installs
the latest TypeScript for itself. It goes by the listed range, so if you switch
to a branch with another version, reinstall dependencies and restart the server.
It enables `runExternalCode` so TypeScript can load the project's content mapper.

For `.ts` files to see the types of the templates they import, install the
[TypeScript Language Server](https://zed.dev/extensions/tsgo) extension and
enable `runExternalCode` for its `typescript-ls` server too. It runs separately
from the server for templates, so `.ts` files see a template's changes once it's
saved.

```jsonc
// settings.json
{
  "languages": {
    "TypeScript": {
      "language_servers": ["typescript-ls", "!vtsls", "!typescript-language-server", "..."],
    },
    "TSX": {
      "language_servers": ["typescript-ls", "!vtsls", "!typescript-language-server", "..."],
    },
  },
  "lsp": {
    "typescript-ls": {
      "initialization_options": { "runExternalCode": true },
    },
  },
}
```

Renaming and highlighting a symbol's other uses work in a template's script, not
in its styles: Zed asks only one of a file's language servers for them, so the
Marko server leaves both to TypeScript. If you'd rather have them in styles, set
`leaveToTypeScript` to an empty list, or to `["rename"]` for highlights alone:

```jsonc
// settings.json
{
  "lsp": {
    "marko": {
      "initialization_options": { "leaveToTypeScript": [] },
    },
  },
}
```

TypeScript's own settings for templates go under `lsp.marko-typescript.settings`,
eg `{ "typescript": { "inlayHints": { "variableTypes": { "enabled": true } } } }`.

To run another build of either server, set both its `binary.path` and
`binary.arguments`. Setting only `arguments` fails, because Zed then drops the
path of the server's script:

```jsonc
// settings.json
{
  "lsp": {
    "marko": {
      "binary": { "path": "node", "arguments": ["/path/to/language-server/bin.js", "--stdio"] },
    },
    "marko-typescript": {
      "binary": { "path": "node", "arguments": ["/path/to/project/node_modules/tsrs/bin/tsrs", "--lsp", "--stdio"] },
    },
  },
}
```

The grammar is the [@marko/tree-sitter](https://github.com/marko-js/tree-sitter)
parser, fetched and compiled by Zed from the `[grammars.marko]` entry in
`extension.toml`.

## Layout

```
extension.toml          # manifest: [grammars.marko], [language_servers.marko]
                        # and [language_servers.marko-typescript]
Cargo.toml              # Rust/wasm extension crate
src/lib.rs              # installs and launches @marko/language-server and tsc --lsp
languages/marko/
  config.toml           # filetype, comments, brackets
  highlights.scm        # copy of the grammar repo's queries/
  injections.scm        # copy of the grammar repo's queries/
  brackets.scm          # Zed-specific (@open/@close), maintained here
  outline.scm           # Zed-specific (@item/@name), maintained here
```

The Marko language server (`@marko/language-server`) and, when the project has
none, TypeScript are installed from npm on demand into the extension's working
directory and run with Zed's Node. Each is checked for an update the first time
its server starts in a Zed session, and a compatible installed copy is used when
npm cannot be reached. The extension follows the Marko language server's current
major only, so a new major ships with a release of this extension. For embedded
highlighting, install Zed's TypeScript/CSS/SCSS languages.

## Local development

To build the grammar from a local checkout instead of GitHub, point
`[grammars.marko]` at it with a `file://` URL and a committed `rev` (see the
comment in `extension.toml`). Then, in Zed, run `zed: install dev extension`
and select this directory; Zed compiles the Rust extension to wasm and builds
the grammar. Open a `.marko` file to exercise it, and run `zed --foreground`
from a terminal to surface grammar build, query, and language-server errors.
`cargo test` runs the unit tests of `src/lib.rs` on the host.

`highlights.scm` and `injections.scm` are copies of the grammar repo's
tool-agnostic `queries/`; refresh them when the grammar changes:

```sh
cp ../tree-sitter/queries/*.scm languages/marko/
```

`brackets.scm` (delimiter pairs, `@open`/`@close`) and `outline.scm`
(`@item`/`@name`) use Zed-only conventions and have no consumer outside Zed,
so they live here rather than in the grammar repo.
