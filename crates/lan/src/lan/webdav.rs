//! One existing DAV collection per instance. Immutable objects are uploaded before
//! a conditional manifest PUT. No remote path is taken from the world directory.
use super::*;
use bamboo_download::{http_client, read_limited, run};
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode, Url, header};

const HEAD: &str = "bamboo-worlds-v1.json";
const CHUNK: usize = 4 << 20;

pub struct Server {
    base: Url,
    user: String,
    password: String,
}

impl Server {
    pub fn new(address: &str, user: String, password: String) -> Result<Self> {
        let message = tr!("请输入 HTTPS 目录地址，不要在地址中包含凭据。");
        let mut base = Url::parse(address.trim()).ok().context(message)?;
        let local = base
            .host_str()
            .is_some_and(|h| matches!(h, "127.0.0.1" | "[::1]"));
        ensure!(
            (base.scheme() == "https" || (local && base.scheme() == "http"))
                && base.username().is_empty()
                && base.password().is_none()
                && base.query().is_none()
                && base.fragment().is_none()
                && !user.contains(':')
                && (!user.is_empty() || password.is_empty()),
            message
        );
        if !base.path().ends_with('/') {
            base.path_segments_mut().ok().context(message)?.push("");
        }
        Ok(Self {
            base,
            user,
            password,
        })
    }

    pub fn sync(self, root: PathBuf, profile: Profile, progress: &Progress) -> Result<Summary> {
        progress.check()?;
        let client = http_client(
            self.base.scheme() == "https",
            true,
            0,
            Duration::from_secs(90),
        )?;
        let dav = Dav {
            server: self,
            client,
        };
        run(dav.sync(root, profile, progress))
    }
}

pub struct Summary {
    pub uploaded: usize,
    pub downloaded: usize,
    pub copies: Vec<String>,
}

struct Dav {
    server: Server,
    client: Client,
}

impl Dav {
    fn request(&self, method: Method, name: &str) -> Result<RequestBuilder> {
        let url = self.server.base.join(name)?;
        let request = self.client.request(method, url);
        Ok(if self.server.user.is_empty() {
            request
        } else {
            request.basic_auth(&self.server.user, Some(&self.server.password))
        })
    }

    async fn send(request: RequestBuilder) -> Result<Response> {
        let r = request
            .send()
            .await
            .map_err(|e| e.without_url())
            .context(tr!("WebDAV 连接失败，请检查网络后重试。"))?;
        ensure!(
            r.status() != StatusCode::PRECONDITION_FAILED,
            tr!("云端存档已变化，请重新同步。")
        );
        Ok(r)
    }

    async fn manifest(&self, profile: Profile) -> Result<(List, Option<header::HeaderValue>)> {
        let response = Self::send(self.request(Method::GET, HEAD)?).await?;
        if response.status() == StatusCode::NOT_FOUND {
            let mut peer = [0; 16];
            getrandom::fill(&mut peer).map_err(|_| anyhow::anyhow!("WebDAV ID"))?;
            return Ok((
                List {
                    profile,
                    peer,
                    scope: Scope::Worlds,
                    entries: Index::new(),
                },
                None,
            ));
        }
        ensure!(
            response.status() == StatusCode::OK,
            "WebDAV GET: {}",
            response.status()
        );
        let etag = response
            .headers()
            .get(header::ETAG)
            .filter(|v| v.as_bytes().starts_with(b"\"") && v.as_bytes().ends_with(b"\""))
            .context(tr!("WebDAV 服务器没有提供强 ETag，已停止同步。"))?
            .clone();
        let list: List = serde_json::from_slice(&read_limited(response, MAX_LIST).await?)?;
        ensure!(
            list.scope == Scope::Worlds && list.profile == profile,
            tr!("两端 Minecraft 版本、加载器或加载器版本不一致。")
        );
        validate(&list)?;
        Ok((list, Some(etag)))
    }

    async fn put(
        &self,
        name: &str,
        data: Vec<u8>,
        etag: Option<&header::HeaderValue>,
    ) -> Result<()> {
        let req = self.request(Method::PUT, name)?.body(data);
        let req = match etag {
            Some(tag) => req.header(header::IF_MATCH, tag),
            None => req.header(header::IF_NONE_MATCH, "*"),
        };
        let response = Self::send(req).await?;
        ensure!(
            matches!(response.status().as_u16(), 200 | 201 | 204),
            "WebDAV PUT: {}",
            response.status()
        );
        Ok(())
    }
}

// A failed upload can leave unreferenced chunks. Retrying checks each collision
// before reusing it. A failed manifest PUT never authorizes local publication.
impl Dav {
    async fn chunk(&self, name: &str, size: usize) -> Result<Vec<u8>> {
        let r = Self::send(self.request(Method::GET, name)?).await?;
        ensure!(r.status() == StatusCode::OK, "WebDAV GET: {}", r.status());
        let bytes = read_limited(r, size).await?;
        ensure!(bytes.len() == size, tr!("传输文件校验失败，请重新接收。"));
        Ok(bytes)
    }

    async fn upload(&self, file: &Path, blob: &Blob, progress: &Progress) -> Result<()> {
        let mut input = snapshots::file(file)?;
        for (part, size) in parts(blob) {
            progress.check()?;
            let mut bytes = vec![0; size];
            input.read_exact(&mut bytes)?;
            let req = self
                .request(Method::PUT, &part)?
                .header(header::IF_NONE_MATCH, "*")
                .body(bytes.clone());
            let r = req.send().await.map_err(|e| e.without_url())?;
            if r.status() == StatusCode::PRECONDITION_FAILED {
                ensure!(
                    self.chunk(&part, size).await? == bytes,
                    tr!("传输文件校验失败，请重新接收。")
                );
            } else {
                ensure!(
                    matches!(r.status().as_u16(), 200 | 201 | 204),
                    "WebDAV PUT: {}",
                    r.status()
                );
                progress.bytes.fetch_add(size as u64, Relaxed);
            }
        }
        Ok(())
    }

    fn check_local(&self, plan: &Review, guard: &mut Guard, progress: &Progress) -> Result<()> {
        ensure!(
            inventory(&plan.root, Scope::Worlds, guard, progress)? == plan.local,
            tr!("本地文件在核对后发生了变化，请重新核对。")
        );
        Ok(())
    }

    async fn sync(&self, root: PathBuf, profile: Profile, progress: &Progress) -> Result<Summary> {
        let (mut remote, etag) = self.manifest(profile).await?;
        let mut guard = Guard::acquire(&root)?;
        let local = inventory(&root, Scope::Worlds, &mut guard, progress)?;
        validate(&List {
            profile: remote.profile.clone(),
            peer: remote.peer,
            scope: Scope::Worlds,
            entries: local.clone(),
        })?;
        let mut plan = Review::prepare(root.clone(), None, remote, local)?;
        let temp = tempfile::tempdir_in(&root)?;
        let mut sources: BTreeMap<String, PathBuf> = plan
            .local
            .iter()
            .map(|(path, b)| (b.hash.clone(), root.join("game").join(path)))
            .collect();
        let incoming_files = plan.files.iter().map(|key| &plan.list.entries[key]);
        bamboo_storage::storage::check_staging_space(
            &root,
            incoming_files
                .clone()
                .chain(incoming_files.filter(|b| !sources.contains_key(&b.hash))),
        )?;
        let mut downloaded = 0;
        for key in &plan.files {
            let blob = &plan.list.entries[key];
            if sources.contains_key(&blob.hash) {
                continue;
            }
            let path = temp.path().join(&blob.hash);
            let mut file = File::create_new(&path)?;
            for (part, size) in parts(blob) {
                progress.check()?;
                file.write_all(&self.chunk(&part, size).await?)?;
                progress.bytes.fetch_add(size as u64, Relaxed);
            }
            drop(file);
            ensure!(
                Blob::inspect(&path)? == *blob,
                tr!("传输文件校验失败，请重新接收。")
            );
            sources.insert(blob.hash.clone(), path);
            downloaded += 1;
        }

        remote = List {
            profile: plan.list.profile.clone(),
            peer: plan.list.peer,
            scope: Scope::Worlds,
            entries: plan.local.clone(),
        };
        // Apply the exact same destination names as the LAN plan on both ends.
        // A conflict preserves the local original and publishes the incoming copy.
        let incoming = worlds(&plan.list.entries);
        for (name, dest) in &plan.worlds {
            let prefix = format!("saves/{dest}/");
            remote.entries.retain(|key, _| !key.starts_with(&prefix));
            for (key, b) in &incoming[name.as_str()] {
                remote.entries.insert(format!("{prefix}{key}"), b.clone());
            }
        }
        validate(&remote)?;
        let mut uploaded = 0;
        if remote.entries != plan.list.entries {
            let data = serde_json::to_vec(&remote)?;
            ensure!(data.len() <= MAX_LIST, tr!("传输清单过大"));
            let mut known = plan
                .list
                .entries
                .values()
                .map(|b| &b.hash)
                .collect::<BTreeSet<_>>();
            for b in remote.entries.values() {
                if known.insert(&b.hash) {
                    progress.check()?;
                    // Freeze each source before publishing immutable, hash-addressed parts.
                    let mut staged = tempfile::NamedTempFile::new_in(temp.path())?;
                    std::io::copy(&mut snapshots::file(&sources[&b.hash])?, &mut staged)?;
                    ensure!(
                        Blob::inspect(staged.path())? == *b,
                        tr!("本地文件在核对后发生了变化，请重新核对。")
                    );
                    self.upload(staged.path(), b, progress).await?;
                    uploaded += 1;
                }
            }
            progress.check()?;
            self.check_local(&plan, &mut guard, progress)?;
            self.put(HEAD, data, etag.as_ref()).await?;
        }
        if !plan.files.is_empty() {
            self.check_local(&plan, &mut guard, progress)?;
        }
        for (name, files) in worlds(&remote.entries) {
            plan.next.insert(name.into(), fingerprint(&files)?);
        }
        let sources = sources
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect();
        plan.publish(&mut guard, &sources, progress)?;
        Ok(Summary {
            uploaded,
            downloaded,
            copies: plan.copies,
        })
    }
}

fn parts(blob: &Blob) -> impl Iterator<Item = (String, usize)> + '_ {
    (0..blob.size.div_ceil(CHUNK as u64)).map(|i| {
        let size = (blob.size - i * CHUNK as u64).min(CHUNK as u64) as usize;
        (format!("bamboo-{}-{i}", blob.hash), size)
    })
}
