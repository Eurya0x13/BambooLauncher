//! Prepare one GNU loader search path per game. Never enumerate the shared cache as a search path.
mod debian;
mod elf;
use crate::minecraft::Loader;
use anyhow::{Context, Result, ensure};
use debian::Provider;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Cursor, Read, Seek, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
};
use zip::ZipArchive;

fn sha(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

const MAX_IMAGE: u64 = 32 << 20;

fn safe_member(path: &str) -> bool {
    !path.contains('\\') && !path.split('/').any(|p| matches!(p, "" | "." | ".."))
}

fn eligible(path: &str) -> bool {
    if !path.ends_with(".so") || !safe_member(path) {
        return false;
    }

    // Snappy uses Linux/aarch64, LZ4 uses linux/aarch64. Keep the ZIP key unchanged.
    let mut linux = false;
    for part in path.split('/') {
        if (linux && (part.eq_ignore_ascii_case("arm64") || part.eq_ignore_ascii_case("aarch64")))
            || part.eq_ignore_ascii_case("linux-arm64")
            || part.eq_ignore_ascii_case("linux-aarch64")
        {
            return true;
        }

        linux = part.eq_ignore_ascii_case("linux");
    }

    false
}

#[derive(Default)]
struct Plan {
    approved: BTreeMap<String, u64>,
    sqlite: BTreeMap<String, Option<Vec<u8>>>,
    needs: Versions,
}

struct Budget {
    images: u64,
    nested: u64,
    archives: usize,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            images: 128 << 20,
            nested: 256 << 20,
            archives: 1024,
        }
    }
}

impl Plan {
    // Only mods/ roots require a loader marker. Classpath and embedded libraries
    // are usually plain Maven artifacts with no loader metadata.
    fn scan(&mut self, path: &Path, loader: Option<Loader>, budget: &mut Budget) -> Result<()> {
        let jar = ZipArchive::new(File::open(path)?)?;
        if let Some(loader) = loader {
            let valid = jar.file_names_raw().any(|n| match n {
                b"fabric.mod.json" => matches!(loader, Loader::Fabric | Loader::Quilt),
                b"quilt.mod.json" => loader == Loader::Quilt,
                b"META-INF/mods.toml" => matches!(loader, Loader::Forge | Loader::NeoForge),
                b"META-INF/neoforge.mods.toml" => loader == Loader::NeoForge,
                b"mcmod.info" => loader == Loader::Forge,
                _ => false,
            });

            if !valid {
                return Ok(());
            }
        }

        self.archive(jar, 0, budget)
    }

    fn archive<R: Read + Seek>(
        &mut self,
        mut jar: ZipArchive<R>,
        depth: usize,
        budget: &mut Budget,
    ) -> Result<()> {
        // Only inflate candidate resources. Never extract the archive tree to storage.
        let names: Vec<_> = jar
            .file_names_raw()
            .filter(|n| n.ends_with(b".so") || (depth < 4 && n.ends_with(b".jar")))
            .filter_map(|n| std::str::from_utf8(n).ok())
            .filter(|n| eligible(n) || (n.ends_with(".jar") && safe_member(n)))
            .map(str::to_owned)
            .collect();

        for name in names {
            let nested = name.ends_with(".jar");
            let Ok(entry) = jar.by_name(&name) else {
                continue;
            };

            let size = entry.size();

            let bytes = if nested {
                if budget.archives == 0 || !(22..=64 << 20).contains(&size) {
                    continue;
                }

                budget.archives -= 1;
                &mut budget.nested
            } else {
                if !(64..=MAX_IMAGE).contains(&size) {
                    continue;
                }

                &mut budget.images
            };

            if size > *bytes {
                continue;
            }

            *bytes -= size;
            let mut data = Vec::new();
            if entry.take(size + 1).read_to_end(&mut data).is_err() || data.len() as u64 != size {
                continue;
            }

            if nested {
                if let Ok(child) = ZipArchive::new(Cursor::new(data)) {
                    self.archive(child, depth + 1, budget)?;
                }

                continue;
            }

            let Ok(image) = elf::parse(&data) else {
                continue;
            };

            self.approved.insert(sha(&data), size);

            // SQLite JDBC may be relocated by a mod. Its OSInfo selects Linux-Android
            // even when the JAR only contains the Linux driver. Keep the original
            // loader in charge if an Android resource or competing provider exists.
            if let Some(pkg) = name.strip_suffix("/native/Linux/aarch64/libsqlitejdbc.so")
                && pkg.ends_with("sqlite")
                && pkg
                    .split('/')
                    .all(|part| part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
                && jar
                    .by_name(&format!("{pkg}/SQLiteJDBCLoader.class"))
                    .is_ok()
            {
                let android = format!("{pkg}/native/Linux-Android/aarch64/libsqlitejdbc.so");
                let fallback = jar.by_name(&android).is_err().then_some(data);
                self.sqlite
                    .entry(pkg.replace('/', "."))
                    .and_modify(|entry| *entry = None)
                    .or_insert(fallback);
            }

            for (lib, versions) in image.needs {
                self.needs.entry(lib).or_default().extend(versions);
            }
        }

        Ok(())
    }
}

pub(super) struct Sources<'a> {
    pub game: &'a Path,
    pub loader: Loader,
    pub classpath: &'a [String],
    pub libraries: &'a Path,
}

impl Sources<'_> {
    fn paths(&self) -> Result<BTreeMap<std::path::PathBuf, Option<Loader>>> {
        let mut paths = BTreeMap::new();
        let mods = self.game.join("mods");

        if matches!(
            self.loader,
            Loader::Fabric | Loader::Forge | Loader::NeoForge | Loader::Quilt
        ) && mods.symlink_metadata().is_ok_and(|m| m.is_dir())
        {
            for entry in fs::read_dir(mods)? {
                let entry = entry?;
                let path = entry.path();

                if path.extension().is_some_and(|ext| ext == "jar")
                    && !entry.file_name().to_string_lossy().starts_with('.')
                    && entry.file_type()?.is_file()
                {
                    paths.insert(path, Some(self.loader));
                }
            }
        }

        // Do not approve unrelated versions from the shared libraries cache.
        if let Ok(root) = self.libraries.canonicalize() {
            for path in self.classpath.iter().map(Path::new) {
                if path.starts_with(self.libraries)
                    && path.extension().is_some_and(|ext| ext == "jar")
                    && path.symlink_metadata().is_ok_and(|m| m.is_file())
                    && let Ok(file) = path.canonicalize()
                    && file.starts_with(&root)
                {
                    paths.insert(file, None);
                }
            }
        }

        Ok(paths)
    }
}

fn cache_image(
    root: &Path,
    soname: &str,
    hash: &str,
    fetch: impl FnOnce() -> Result<Vec<u8>>,
) -> Result<elf::Image> {
    ensure!(hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()));
    ensure!(Path::new(soname).file_name() == Some(soname.as_ref()));
    let dir = root.join(hash);
    fs::create_dir_all(&dir)?;
    ensure!(root.symlink_metadata()?.is_dir() && dir.symlink_metadata()?.is_dir());
    let file = dir.join(soname);

    // Only the named object may be visible to ld.so, never stale siblings or symlinks.
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        ensure!(
            entry.path() == file && entry.file_type()?.is_file(),
            "unexpected guest cache entry"
        );
    }

    if let Ok(meta) = file.symlink_metadata()
        && meta.is_file()
        && meta.permissions().readonly()
        && meta.len() <= MAX_IMAGE
    {
        let data = fs::read(&file)?;
        if sha(&data) == hash {
            let img = elf::parse(&data)?;
            ensure!(img.soname.as_deref() == Some(soname));
            return Ok(img);
        }
    }

    let data = fetch()?;
    ensure!(
        data.len() as u64 <= MAX_IMAGE && sha(&data) == hash,
        "guest digest mismatch"
    );
    let image = elf::parse(&data)?;
    ensure!(
        image.soname.as_deref() == Some(soname),
        "guest SONAME mismatch"
    );
    let mut temp = tempfile::NamedTempFile::new_in(root)?;
    temp.write_all(&data)?;
    temp.as_file()
        .set_permissions(fs::Permissions::from_mode(0o400))?;
    temp.persist(file)?;

    Ok(image)
}

type Versions = BTreeMap<String, BTreeSet<String>>;

// The SDK table stays alive through resolution. Borrow each row and only split
// the version fields of libraries that a mod actually requests.
type Runtime<'a> = BTreeMap<&'a str, &'a str>;

fn runtime_versions(table: &str) -> Runtime<'_> {
    table
        .lines()
        .map(|line| line.split_once('\t').unwrap_or((line, "")))
        .collect()
}

// Each root owns its external dependency closure, including failures and cycles.
fn resolve(
    root: (String, BTreeSet<String>),
    runtime: &Runtime<'_>,
    mut get: impl FnMut(&str) -> Result<(String, elf::Image)>,
) -> Result<BTreeSet<String>> {
    let mut pending = Versions::new();
    let mut fetched = Versions::new();
    let mut paths = BTreeSet::new();
    let mut next = Some(root);

    while let Some((soname, versions)) = next {
        if let Some(exports) = runtime.get(soname.as_str()) {
            ensure!(
                versions.iter().all(|v| exports.split('\t').any(|e| e == v)),
                "incompatible GNU dependency {soname}: {versions:?}"
            );
        } else {
            if !fetched.contains_key(&soname) {
                let (hash, image) =
                    get(&soname).with_context(|| format!("missing GNU dependency {soname}"))?;
                ensure!(image.soname.as_deref() == Some(soname.as_str()));
                paths.insert(hash);
                fetched.insert(soname.clone(), image.exports);

                for (child, required) in image.needs {
                    pending.entry(child).or_default().extend(required);
                }
            }

            ensure!(
                versions.is_subset(&fetched[&soname]),
                "incompatible GNU dependency {soname}: {versions:?}"
            );
        }

        next = pending.pop_first();
    }

    Ok(paths)
}

#[cfg(test)]
#[path = "../../../../../../test/core/minecraft/guest.rs"]
mod tests;

pub(super) fn prepare(
    sources: Sources<'_>,
    helper: &Path,
    session: &Path,
    private: &Path,
    log: &Path,
    jvm: &mut Vec<std::borrow::Cow<'_, str>>,
) -> Result<()> {
    let mut jar = ZipArchive::new(File::open(helper)?)?;
    if jar.by_name("bamboo-glibc/private-images").is_err() {
        return Ok(());
    }

    let mut versions = String::new();
    jar.by_name("bamboo-glibc/versions.tsv")?
        .read_to_string(&mut versions)?;
    let runtime = runtime_versions(&versions);
    let mut budget = Budget::default();
    let mut plan = Plan::default();
    let warn = |msg: String| {
        if let Ok(mut file) = fs::OpenOptions::new().append(true).open(log) {
            let _ = writeln!(file, "Bamboo GNU JNI: {msg}");
        }
    };

    for (path, loader) in sources.paths()? {
        if let Err(err) = plan.scan(&path, loader, &mut budget) {
            warn(format!("skipping {:?}: {err}", path.file_name()));
        }
    }

    if plan.approved.is_empty() {
        return Ok(());
    }

    let mut manifest = String::new();
    for (hash, size) in plan.approved {
        manifest.push_str(&format!("{hash}\t{size}\n"));
    }

    let mut selected = BTreeSet::new();
    for root in plan.needs {
        match resolve(root, &runtime, |name| Provider::new(private)?.get(name)) {
            Ok(paths) => selected.extend(paths),
            Err(err) => warn(format!("{err:#}")),
        }
    }

    for hash in selected {
        manifest.push_str(&format!("{hash}\tdependency\n"));
    }

    let mut file = tempfile::NamedTempFile::new_in(session)?;
    file.write_all(manifest.as_bytes())?;
    file.persist(session.join("guest-images.tsv"))?;

    for (package, data) in plan.sqlite {
        let Some(data) = data else { continue };

        let prefix = format!("-D{package}.lib.");

        if jvm.iter().any(|arg| arg.starts_with(&prefix)) {
            continue;
        }

        // The driver's own extraction is bypassed. Supply one launch-local file,
        // without placing a JNI library in the persistent dependency cache.
        let dir = session.join(&package);
        fs::create_dir(&dir)?;
        fs::write(dir.join("libsqlitejdbc.so"), data)?;
        jvm.push(format!("{prefix}path={}", dir.display()).into());
    }

    Ok(())
}
