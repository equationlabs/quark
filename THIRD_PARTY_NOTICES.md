# Third-Party Notices & Attributions

Quark is licensed under the **Apache License, Version 2.0** (see [LICENSE](./LICENSE)).
Quark incorporates or distributes the following third-party open-source visual assets and UI frameworks.

---

## 1. Lucide Icons (via `gpui-kit`)

UI and file-tree icons are provided through `gpui-kit`'s bundled **Lucide** icon set.

- **Project:** [Lucide](https://lucide.dev/)
- **License:** ISC License

```text
ISC License

Copyright (c) for portions of Lucide are held by Cole Bemis 2013-2022 as part of Feather (MIT).
All other copyright (c) for Lucide are held by Lucide Contributors 2022.

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
```

---

## 2. Simple Icons (Language File-Type Icons)

The monochrome language file-type SVGs in `crates/quark-ui/assets/file_icons/` (`docker.svg`, `go.svg`, `javascript.svg`, `json.svg`, `markdown.svg`, `php.svg`, `python.svg`, `rust.svg`, `shell.svg`, `toml.svg`, `typescript.svg`, `yaml.svg`) are sourced from **Simple Icons** (with minor silhouette refinements where noted in Git history).

- **Project:** [Simple Icons](https://simpleicons.org/)
- **Artwork License:** [CC0 1.0 Universal (Public Domain Dedication)](https://creativecommons.org/publicdomain/zero/1.0/)

### Trademark Disclaimer

All product names, language logos, and brand marks represented by these file-type icons (including Rust, Docker, Go, Python, PHP, TypeScript, JavaScript, GNU Bash, Markdown, TOML, YAML, and JSON) are the property of their respective owners. Their use in Quark's file tree is strictly nominative to identify file types and does not imply affiliation with or endorsement by the respective trademark holders.

---

## 3. GPUI & `gpui-kit`

Quark's native desktop interface is built on **GPUI** and **`gpui-kit`**.

- **`gpui-kit`:** Copyright Longbridge — [Apache License 2.0](https://github.com/longbridge/gpui-kit)
- **GPUI:** Copyright Zed Industries — [Apache License 2.0](https://github.com/zed-industries/zed)

---

## 4. Forge Logos (GitHub & GitLab)

Quark renders official **GitHub Invertocat** (`crates/quark-ui/assets/forge/github-dark.svg`, `github-light.svg`) and **GitLab Tanuki** (`crates/quark-ui/assets/forge/gitlab.svg`) marks strictly to identify the Git hosting service (`github.com`, `gitlab.com`, or self-hosted GitLab instances) and CLI integration status (`gh` / `glab`). All marks remain the trademarks of GitHub, Inc. and GitLab Inc., respectively, and their nominative use does not imply affiliation or endorsement.

---

## 5. Rust Crate Dependencies

All Rust crate dependencies are continuously audited via `cargo-deny` (`deny.toml`) to ensure strict Apache-2.0 / MIT / BSD / ISC / CC0 compatibility with zero GPL-licensed code.
