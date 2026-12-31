use zed_extension_api::serde_json::{self, json, Value};
use zed_extension_api::settings::LspSettings;
use zed_extension_api::{self as zed, LanguageServerId, Result, Worktree};

// The Marko language server: Marko's own features (tags, attributes,
// formatting, compiler diagnostics, and the HTML and CSS in templates). It
// speaks LSP over stdio; we install it from npm into the extension's working
// directory and run it with Zed's Node.
const MARKO_SERVER_ID: &str = "marko";
const MARKO_SERVER: NpmPackage = NpmPackage {
    name: "@marko/language-server",
    entry: "node_modules/@marko/language-server/bin.js",
    // A newer major may need changes here, so it waits for a release of this
    // extension.
    fits: |version| major(version) == Some(4),
    fallback: "^4",
    wanted: "4.x",
};

// TypeScript 7's language server, for the script in templates: it reads
// `.marko` files through the `@marko/language-tools` content mapper a
// project's tsconfig names (`contentMappers`), which TypeScript 7.1 added.
const TYPESCRIPT_SERVER_ID: &str = "marko-typescript";
const TYPESCRIPT: NpmPackage = NpmPackage {
    name: "typescript",
    entry: "node_modules/typescript/bin/tsc",
    fits: reads_content_mappers,
    fallback: ">=7.1",
    wanted: "7.1 or later",
};

/// A server installed from npm into the extension's working directory.
struct NpmPackage {
    name: &'static str,
    /// The script to run with Node, relative to the working directory.
    entry: &'static str,
    /// Whether the extension can run a version.
    fits: fn(&str) -> bool,
    /// The range to install when npm's `latest` does not fit.
    fallback: &'static str,
    /// The versions that fit, for errors.
    wanted: &'static str,
}

impl NpmPackage {
    /// Installs the package unless a fitting copy is there, and returns the
    /// absolute path of its entry.
    ///
    /// Only the first call in a session (while `checked` is false) asks npm
    /// for an update, so later server starts do not wait on the registry.
    /// Zed only reports npm's `latest`. If it doesn't fit, let npm resolve
    /// the fallback range once per session. Keep a compatible installation
    /// when offline.
    fn install(&self, checked: &mut bool, language_server_id: &LanguageServerId) -> Result<String> {
        let path = std::env::current_dir()
            .unwrap()
            .join(self.entry)
            .to_string_lossy()
            .into_owned();
        let installed = self.installed_version()?;
        let installed_fits = installed.as_deref().is_some_and(self.fits);
        if *checked && installed_fits {
            return Ok(path);
        }

        zed::set_language_server_installation_status(
            language_server_id,
            &zed::LanguageServerInstallationStatus::CheckingForUpdate,
        );
        let wanted = match zed::npm_package_latest_version(self.name) {
            Ok(latest) if (self.fits)(&latest) => latest,
            Ok(_) => self.fallback.to_string(),
            Err(error) if !installed_fits => {
                return Err(match installed {
                    Some(version) => format!(
                        "'{}' {} is needed, but {version} is installed and checking \
                         npm failed: {error}",
                        self.name, self.wanted
                    ),
                    None => error,
                });
            }
            Err(_) => {
                *checked = true;
                return Ok(path);
            }
        };

        if installed.as_deref() != Some(wanted.as_str()) {
            zed::set_language_server_installation_status(
                language_server_id,
                &zed::LanguageServerInstallationStatus::Downloading,
            );
            if let Err(error) = zed::npm_install_package(self.name, &wanted) {
                if !installed_fits {
                    return Err(error);
                }
            }
        }

        match self.installed_version()? {
            Some(version) if (self.fits)(&version) => {
                *checked = true;
                Ok(path)
            }
            Some(version) => Err(format!(
                "'{}' {} is needed, but npm installed {version}",
                self.name, self.wanted
            )),
            None => Err(format!(
                "installed package '{}' did not contain expected path '{}'",
                self.name, self.entry
            )),
        }
    }

    /// The installed version, if the entry exists.
    fn installed_version(&self) -> Result<Option<String>> {
        if !std::fs::metadata(self.entry).is_ok_and(|stat| stat.is_file()) {
            return Ok(None);
        }
        zed::npm_package_installed_version(self.name)
    }
}

/// A TypeScript 7 a project can list in its `package.json` for the extension
/// to run instead of its own copy.
struct ProjectTypeScript {
    name: &'static str,
    /// The language server's script, relative to the project root.
    entry: &'static str,
    /// The command for `entry` that installing the package links into
    /// `node_modules/.bin`.
    command: &'static str,
}

/// In order of preference: a project lists tsrs, a Rust port of TypeScript 7,
/// only to use it, where `typescript` is often there for other tools too.
const PROJECT_TYPESCRIPTS: [ProjectTypeScript; 2] = [
    ProjectTypeScript {
        name: "tsrs",
        entry: "node_modules/tsrs/bin/tsrs",
        command: "tsrs",
    },
    ProjectTypeScript {
        name: TYPESCRIPT.name,
        entry: TYPESCRIPT.entry,
        command: "tsc",
    },
];

/// The project's own TypeScript language server, when its root `package.json`
/// lists one that reads templates and it is installed in `node_modules`.
///
/// This trusts the listed range, as Zed's API cannot reliably read files in an
/// ignored directory. `which` can still tell whether the package is there: by
/// its entry, or on Windows by the `.cmd` in `node_modules/.bin`.
///
/// Anything else gets the extension's copy: hoisted dependencies, Yarn PnP, a
/// pnpm catalog, or a project that is not installed yet.
fn project_typescript(worktree: &Worktree) -> Option<String> {
    let package: Value =
        serde_json::from_str(&worktree.read_text_file("package.json").ok()?).ok()?;
    let root = worktree.root_path();
    let entry = project_typescript_entry(&package, |typescript| {
        [
            typescript.entry.to_string(),
            format!("node_modules/.bin/{}", typescript.command),
        ]
        .iter()
        .any(|path| worktree.which(&format!("{root}/{path}")).is_some())
    })?;
    Some(format!("{root}/{entry}"))
}

/// The entry of the first of `PROJECT_TYPESCRIPTS` that `package` lists at a
/// version that reads templates and that is `installed`.
fn project_typescript_entry(
    package: &Value,
    installed: impl Fn(&ProjectTypeScript) -> bool,
) -> Option<&'static str> {
    PROJECT_TYPESCRIPTS
        .iter()
        .find(|typescript| {
            ["devDependencies", "dependencies"].iter().any(|field| {
                package[field][typescript.name]
                    .as_str()
                    .is_some_and(range_reads_content_mappers)
            }) && installed(typescript)
        })
        .map(|typescript| typescript.entry)
}

struct MarkoExtension {
    /// Whether each package was checked against npm this session: Zed keeps
    /// the extension loaded for as long as it runs.
    checked_marko_server: bool,
    checked_typescript: bool,
}

impl zed::Extension for MarkoExtension {
    fn new() -> Self {
        Self {
            checked_marko_server: false,
            checked_typescript: false,
        }
    }

    fn language_server_command(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<zed::Command> {
        let (script, args) = if language_server_id.as_ref() == TYPESCRIPT_SERVER_ID {
            let script = match project_typescript(worktree) {
                Some(path) => path,
                None => TYPESCRIPT.install(&mut self.checked_typescript, language_server_id)?,
            };
            (script, ["--lsp", "--stdio"].as_slice())
        } else {
            let script =
                MARKO_SERVER.install(&mut self.checked_marko_server, language_server_id)?;
            (script, ["--stdio"].as_slice())
        };

        Ok(zed::Command {
            command: zed::node_binary_path()?,
            args: std::iter::once(script)
                .chain(args.iter().map(|arg| arg.to_string()))
                .collect(),
            env: Vec::new(),
        })
    }

    fn language_server_initialization_options(
        &mut self,
        language_server_id: &LanguageServerId,
        _worktree: &Worktree,
    ) -> Result<Option<Value>> {
        Ok(initialization_options(language_server_id.as_ref()))
    }

    /// What the user has under `settings` in a server's `lsp` settings.
    fn language_server_workspace_configuration(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<Option<Value>> {
        Ok(LspSettings::for_worktree(language_server_id.as_ref(), worktree)?.settings)
    }
}

/// The extension's defaults, which Zed merges the user's `lsp` settings over.
fn initialization_options(server_id: &str) -> Option<Value> {
    match server_id {
        // Content mappers run code from the project's node_modules, which
        // TypeScript does only when asked to.
        TYPESCRIPT_SERVER_ID => Some(json!({ "runExternalCode": true })),
        MARKO_SERVER_ID => Some(json!({
            // TypeScript serves the templates of a project naming the content
            // mapper; both servers report a script's syntax errors there.
            "typescript": "configured",
            // Zed asks only the first server offering a rename or highlights,
            // even when it has no answer, and the Marko server answers them
            // only in styles: it stops offering them, so TypeScript is asked.
            "leaveToTypeScript": ["rename", "documentHighlight"],
        })),
        _ => None,
    }
}

fn major(version: &str) -> Option<u64> {
    version.split('.').next()?.parse().ok()
}

/// TypeScript and tsrs both support content mappers in stable releases from
/// 7.1. A missing or wildcard minor in a range (`^8`, `7.x`) means 0.
fn reads_content_mappers(version: &str) -> bool {
    if version.contains('-') {
        return false;
    }
    let mut parts = version.split('.');
    let major: Option<u64> = parts.next().and_then(|part| part.parse().ok());
    let minor: Option<u64> = match parts.next() {
        None | Some("x" | "X" | "*") => Some(0),
        Some(part) => part.parse().ok(),
    };
    matches!((major, minor), (Some(major), Some(minor)) if (major, minor) >= (7, 1))
}

/// Each `||` alternative must start at a supported version. Dist-tags,
/// protocols and ranges with no lower bound do not count.
fn range_reads_content_mappers(range: &str) -> bool {
    range.split("||").all(|alternative| {
        let alternative = alternative.trim_start();
        let version = alternative
            .strip_prefix(">=")
            .or_else(|| alternative.strip_prefix(['^', '~', '=']))
            .unwrap_or(alternative)
            .trim_start()
            .trim_start_matches('v');
        let version = version.split_whitespace().next().unwrap_or_default();
        reads_content_mappers(version)
    })
}

zed::register_extension!(MarkoExtension);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marko_server_fits_its_major_only() {
        assert!((MARKO_SERVER.fits)("4.0.0"));
        assert!((MARKO_SERVER.fits)("4.2.1-next.0"));
        assert!(!(MARKO_SERVER.fits)("3.4.0"));
        assert!(!(MARKO_SERVER.fits)("5.0.0"));
        assert!(!(MARKO_SERVER.fits)("latest"));
    }

    #[test]
    fn typescript_versions_from_7_1_read_content_mappers() {
        for version in ["7.1.0", "7.2.3", "8.0.0", "10.0.0"] {
            assert!(reads_content_mappers(version), "{version}");
        }
        for version in ["7.0.2", "7.1.1-rc", "6.0.3", "5.9.3", "7", "beta", ""] {
            assert!(!reads_content_mappers(version), "{version}");
        }
    }

    #[test]
    fn typescript_ranges_count_when_their_lower_bound_reads_content_mappers() {
        for range in [
            "^7.1.2",
            "7.1.0",
            "~7.1.0",
            "=7.1.0",
            "v7.1.0",
            ">=7.1.0",
            ">= 7.1.0",
            ">=7.1.0 <8",
            "7.1.0 - 8",
            "7.1.x",
            "^7.1 || ^8",
            "^8",
            "8.x",
            " ^7.2.0 ",
        ] {
            assert!(range_reads_content_mappers(range), "{range}");
        }
        for range in [
            "^7.1.1-rc",
            "^7.0.0",
            "^7",
            "7.x",
            "7.*",
            "~7.0.2",
            "^6 || ^7.1",
            ">7.0",
            "<8",
            "*",
            "",
            "beta",
            "latest",
            "workspace:^7.1.0",
            "catalog:",
            "npm:typescript@^7.1.0",
        ] {
            assert!(!range_reads_content_mappers(range), "{range}");
        }
    }

    #[test]
    fn project_typescript_prefers_tsrs() {
        let entry = |package| project_typescript_entry(&package, |_| true);
        let tsrs = Some("node_modules/tsrs/bin/tsrs");
        let tsc = Some("node_modules/typescript/bin/tsc");
        assert_eq!(
            entry(json!({ "devDependencies": { "tsrs": "^7.1.0" } })),
            tsrs
        );
        assert_eq!(
            entry(json!({ "devDependencies": { "typescript": "^7.1.2", "tsrs": "^7.1.0" } })),
            tsrs
        );
        // TypeScript 6 kept for other tools (eg typescript-eslint) beside tsrs.
        assert_eq!(
            entry(
                json!({ "dependencies": { "tsrs": "7.1.0" }, "devDependencies": { "typescript": "^6.0.3" } })
            ),
            tsrs
        );
        assert_eq!(
            entry(json!({ "devDependencies": { "typescript": "^7.1.2", "tsrs": "^0.23.0" } })),
            tsc
        );
        assert_eq!(
            entry(json!({ "devDependencies": { "typescript": "^6.0.3" } })),
            None
        );
        assert_eq!(entry(json!({})), None);
    }

    #[test]
    fn marko_server_leaves_rename_and_highlights_to_typescript() {
        assert_eq!(
            initialization_options(MARKO_SERVER_ID),
            Some(json!({
                "typescript": "configured",
                "leaveToTypeScript": ["rename", "documentHighlight"],
            }))
        );
        assert_eq!(
            initialization_options(TYPESCRIPT_SERVER_ID),
            Some(json!({ "runExternalCode": true }))
        );
        assert_eq!(initialization_options("other"), None);
    }

    #[test]
    fn project_typescript_runs_only_when_installed() {
        let package = json!({ "devDependencies": { "typescript": "^7.1.2", "tsrs": "^7.1.0" } });
        let entry = |installed: &[&str]| {
            project_typescript_entry(&package, |typescript| installed.contains(&typescript.name))
        };
        // Not installed yet, Yarn PnP, or hoisted to a parent directory.
        assert_eq!(entry(&[]), None);
        assert_eq!(
            entry(&["typescript"]),
            Some("node_modules/typescript/bin/tsc")
        );
        assert_eq!(entry(&["tsrs"]), Some("node_modules/tsrs/bin/tsrs"));
        assert_eq!(
            entry(&["typescript", "tsrs"]),
            Some("node_modules/tsrs/bin/tsrs")
        );
    }
}
