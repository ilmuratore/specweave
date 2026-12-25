//! `docs: download models`: downloads the llama.cpp release and the reranker model into the
//! models folder next to the index, each checked against its SHA-256.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, bail};
use async_compression::futures::bufread::GzipDecoder;
use futures::{AsyncReadExt as _, AsyncWriteExt as _, io::BufReader};
use gpui::{AppContext as _, Context};
use http_client::{AsyncBody, HttpClient};
use sha2::{Digest as _, Sha256};
use specweave_docs::llm::{
    Download, EMBEDDER, LLAMA_SERVER, RERANKER, llama_directory, llama_server_executable,
    models_directory,
};
use workspace::{Toast, Workspace, notifications::NotificationId};

use crate::{DownloadModels, store::DocsStore};

pub(crate) fn download_models(workspace: &mut Workspace, cx: &mut Context<Workspace>) {
    let models = models_directory(DocsStore::global(cx).read(cx).index_path());
    let client = cx.http_client();
    let id = NotificationId::unique::<DownloadModels>();
    workspace.show_toast(
        Toast::new(
            id.clone(),
            "Downloading the local models: llama.cpp and the Qwen3 reranker and embedding model, about 1.3 GB…",
        ),
        cx,
    );
    cx.spawn(async move |workspace, cx| {
        let result = cx
            .background_spawn(download(client, models, &LLAMA_SERVER, &[&RERANKER, &EMBEDDER]))
            .await;
        if result.is_ok() {
            // The update gives vectors to the paragraphs with the new embedding model.
            cx.update(|cx| DocsStore::global(cx).update(cx, |store, cx| store.reindex(cx)));
        }
        let message = match result {
            Ok(()) => "The local models are ready: docs_extract orders paragraphs with the local reranker, and SpecWeave prepares the search by meaning (shown in the documentation panel).".to_string(),
            Err(error) => format!("Downloading the local models failed: {error:#}"),
        };
        workspace
            .update(cx, |workspace, cx| {
                workspace.show_toast(Toast::new(id, message), cx)
            })
            .ok();
    })
    .detach();
}

/// Downloads what is missing from `models`: the llama.cpp release `server` and the model
/// `files`.
async fn download(
    client: Arc<dyn HttpClient>,
    models: PathBuf,
    server: &'static Download,
    files: &'static [&'static Download],
) -> Result<()> {
    smol::fs::create_dir_all(&models)
        .await
        .with_context(|| format!("creating {}", models.display()))?;
    if !llama_server_executable(&models).is_file() {
        let archive = models.join(server.file);
        fetch(client.as_ref(), server, &archive).await?;
        unpack(&archive, &models).await?;
        smol::fs::remove_file(&archive).await.ok();
        if !llama_server_executable(&models).is_file() {
            bail!(
                "{} has no {}",
                server.file,
                llama_server_executable(&models).display()
            );
        }
    }
    for file in files {
        let path = models.join(file.file);
        if !path.is_file() {
            fetch(client.as_ref(), file, &path).await?;
        }
    }
    Ok(())
}

/// Downloads `download` to `destination`, through a partial file renamed only once its
/// SHA-256 matches.
async fn fetch(client: &dyn HttpClient, download: &Download, destination: &Path) -> Result<()> {
    let partial = destination.with_file_name(format!("{}.part", download.file));
    let response = client
        .get(download.url, AsyncBody::empty(), true)
        .await
        .with_context(|| format!("downloading {}", download.url))?;
    if !response.status().is_success() {
        bail!("downloading {}: HTTP {}", download.url, response.status());
    }
    let mut body = response.into_body();
    let mut file = smol::fs::File::create(&partial)
        .await
        .with_context(|| format!("creating {}", partial.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    loop {
        let read = body
            .read(&mut buffer)
            .await
            .with_context(|| format!("downloading {}", download.url))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read])
            .await
            .with_context(|| format!("writing {}", partial.display()))?;
    }
    file.flush().await?;
    drop(file);
    let sha256 = format!("{:x}", hasher.finalize());
    if sha256 != download.sha256 {
        smol::fs::remove_file(&partial).await.ok();
        bail!(
            "{} has SHA-256 {sha256}, expected {}",
            download.file,
            download.sha256
        );
    }
    smol::fs::rename(&partial, destination)
        .await
        .with_context(|| format!("renaming {}", partial.display()))
}

/// Unpacks the llama.cpp release into its folder, through a temporary folder moved into place
/// at the end, so that no reranker starts from a release unpacked in part.
async fn unpack(archive: &Path, models: &Path) -> Result<()> {
    let target = llama_directory(models);
    let staging = models.join(".llama-unpack");
    smol::fs::remove_dir_all(&staging).await.ok();
    smol::fs::create_dir_all(&staging).await?;
    let file = smol::fs::File::open(archive)
        .await
        .with_context(|| format!("opening {}", archive.display()))?;
    let unpacked = if archive
        .extension()
        .is_some_and(|extension| extension == "zip")
    {
        // The Windows archive holds its files at the top.
        util::archive::extract_zip(&staging, file).await?;
        staging.clone()
    } else {
        // The Linux archive holds them in a folder named like the target.
        async_tar::Archive::new(GzipDecoder::new(BufReader::new(file)))
            .unpack(&staging)
            .await
            .with_context(|| format!("unpacking {}", archive.display()))?;
        staging.join(target.file_name().context("llama.cpp folder name")?)
    };
    smol::fs::remove_dir_all(&target).await.ok();
    smol::fs::rename(&unpacked, &target)
        .await
        .with_context(|| format!("moving the llama.cpp release to {}", target.display()))?;
    smol::fs::remove_dir_all(&staging).await.ok();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::io::Cursor;
    use http_client::{FakeHttpClient, Response};

    fn sha256(bytes: &[u8]) -> &'static str {
        String::leak(format!("{:x}", Sha256::digest(bytes)))
    }

    /// A release archive like the Linux one: the files in a folder named after the release.
    fn release_archive() -> Vec<u8> {
        smol::block_on(async {
            let mut builder = async_tar::Builder::new(Vec::new());
            let executable = format!(
                "llama-{}/llama-server{}",
                specweave_docs::llm::LLAMA_VERSION,
                std::env::consts::EXE_SUFFIX
            );
            let mut header = async_tar::Header::new_gnu();
            header.set_size(6);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(&mut header, executable, Cursor::new(b"server"))
                .await
                .expect("tar entry");
            let tar = builder.into_inner().await.expect("tar");
            let mut gzip = async_compression::futures::write::GzipEncoder::new(Vec::new());
            gzip.write_all(&tar).await.expect("gzip");
            gzip.close().await.expect("gzip");
            gzip.into_inner()
        })
    }

    fn client(archive: Vec<u8>) -> Arc<dyn HttpClient> {
        FakeHttpClient::create(move |request| {
            let body = if request.uri().path().ends_with(".tar.gz") {
                archive.clone()
            } else {
                b"model".to_vec()
            };
            async move { Ok(Response::new(AsyncBody::from(body))) }
        })
    }

    #[test]
    fn models_are_downloaded_checked_and_unpacked() {
        let archive = release_archive();
        let server: &'static Download = Box::leak(Box::new(Download {
            url: "https://example.com/llama.tar.gz",
            sha256: sha256(&archive),
            file: "llama.tar.gz",
        }));
        let model: &'static Download = Box::leak(Box::new(Download {
            url: "https://example.com/model.gguf",
            sha256: sha256(b"model"),
            file: "model.gguf",
        }));
        let directory = tempfile::tempdir().expect("temporary directory");
        let models = directory.path().join("models");
        smol::block_on(download(
            client(archive),
            models.clone(),
            server,
            Box::leak(Box::new([model])),
        ))
        .expect("download");
        assert_eq!(
            std::fs::read(llama_server_executable(&models)).expect("executable"),
            b"server"
        );
        assert_eq!(
            std::fs::read(models.join("model.gguf")).expect("model"),
            b"model"
        );
        let mut left: Vec<_> = std::fs::read_dir(&models)
            .expect("models")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .into_string()
                    .expect("name")
            })
            .collect();
        left.sort();
        assert_eq!(
            left,
            vec![
                format!("llama-{}", specweave_docs::llm::LLAMA_VERSION),
                "model.gguf".to_string()
            ]
        );
    }

    #[test]
    fn a_wrong_checksum_leaves_nothing() {
        let archive = release_archive();
        let server: &'static Download = Box::leak(Box::new(Download {
            url: "https://example.com/llama.tar.gz",
            sha256: sha256(b"something else"),
            file: "llama.tar.gz",
        }));
        let directory = tempfile::tempdir().expect("temporary directory");
        let models = directory.path().join("models");
        let error = smol::block_on(download(
            client(archive),
            models.clone(),
            server,
            &[&RERANKER],
        ))
        .expect_err("checksum");
        assert!(format!("{error:#}").contains("llama.tar.gz has SHA-256"));
        assert_eq!(std::fs::read_dir(&models).expect("models").count(), 0);
    }
}
