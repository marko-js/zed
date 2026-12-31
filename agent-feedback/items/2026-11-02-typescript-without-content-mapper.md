---
type: perf
impact: low
effort: low
site: src/lib.rs › MarkoExtension::language_server_command
---

# Skip TypeScript for templates in a project that names no content mapper

`language_server_command` starts `marko-typescript` for every project with a Marko file, installing TypeScript 7 into the extension when the project has none, even when the project's tsconfig names no content mapper for `.marko`. TypeScript then serves those templates nothing. Reading the root `tsconfig.json` (or `jsconfig.json`) for a `contentMappers` entry with `.marko` before installing, and telling the user how to set the project up when there is none, would save the install and make the missing setup visible.

Check: open a `.marko` file in a project whose tsconfig has no `contentMappers`; Zed starts `TypeScript (Marko)` and it reports nothing for the template.
