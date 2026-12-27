//! Xsource's isolated local MCP host. Only the protocol writes to stdout.
mod api;
mod copies;
mod input;
mod play;
mod render;
mod session;
mod world;

#[cfg(test)]
mod tests;

use anyhow::{Context, Result, bail, ensure};
use rmcp::ServiceExt;
use std::{env, path::PathBuf};

struct Settings {
    root: PathBuf,
    local: Option<PathBuf>,
}

fn settings() -> Result<Option<Settings>> {
    let mut args = env::args_os().skip(1);
    let mut root = env::current_dir()?;
    let mut local = None;
    while let Some(key) = args.next() {
        match key.to_str() {
            Some("--root") => root = args.next().context("Укажите папку после --root")?.into(),
            Some("--scene") => {
                let file = PathBuf::from(args.next().context("Укажите файл после --scene")?);
                ensure!(
                    file.is_file()
                        && file
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("xscene")
                                || ext.eq_ignore_ascii_case("vmf")),
                    "Допустим локальный файл .vmf или .xscene"
                );
                local = Some(file.canonicalize()?);
            }
            Some("-h" | "--help") => {
                eprintln!(
                    "xsource-mcp [--root КАТАЛОГ] [--scene ФАЙЛ]\nЛокальный MCP-сервер Xsource через stdin/stdout. Выход при закрытии ввода."
                );
                return Ok(None);
            }
            _ => bail!("Неизвестный параметр. Справка по --help"),
        }
    }
    ensure!(root.is_dir(), "Укажите существующий каталог проекта");
    Ok(Some(Settings {
        root: root.canonicalize()?,
        local,
    }))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let Some(options) = settings()? else {
        return Ok(());
    };
    let (api, worker) = api::Studio::start(options)?;
    let server = api.serve(rmcp::transport::stdio()).await?;
    server.waiting().await?;
    worker
        .join()
        .map_err(|_| anyhow::anyhow!("Поток сцены завершился с ошибкой"))?;
    Ok(())
}
