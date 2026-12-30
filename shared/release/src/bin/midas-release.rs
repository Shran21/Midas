//! Describes a release and puts the publisher's signature to it. The key stays where it is: this
//! program only writes down what has to be signed, and checks what came back.

use std::{
    io::Read,
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{Parser, Subcommand};
use midas_release::{Key, MAX_PACKAGE, Package, Platform, Release, Signed, Version, to_sign};
use ring::digest::{Context, SHA256};

/// Prepares signed releases of the MIDAS agent.
#[derive(Parser)]
#[command(version)]
struct Arguments {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Write down what the release is made of, and the bytes to sign.
    Describe {
        #[arg(long)]
        version: Version,
        /// The oldest version a device may return to.
        #[arg(long)]
        rollback_to: Version,
        /// UTC, such as 2026-12-31T10:00:00Z.
        #[arg(long)]
        created_at: String,
        /// The installers; .msi, .deb and .rpm, at most one of each.
        #[arg(required = true)]
        packages: Vec<PathBuf>,
        /// Receives release.json and release.to-sign.
        #[arg(long)]
        output: PathBuf,
    },
    /// Join the raw Ed25519 signature to the description, once it holds.
    Seal {
        #[arg(long)]
        description: PathBuf,
        #[arg(long)]
        signature: PathBuf,
        /// The publisher's public key, 32 bytes in base64.
        #[arg(long)]
        key: Key,
        #[arg(long)]
        output: PathBuf,
    },
    /// Check a signed release and the installers in its folder.
    Verify {
        #[arg(long)]
        key: Key,
        release: PathBuf,
    },
}

type Result<T> = std::result::Result<T, String>;

fn main() -> ExitCode {
    let result = match Arguments::parse().action {
        Action::Describe {
            version,
            rollback_to,
            created_at,
            packages,
            output,
        } => describe(version, rollback_to, created_at, &packages, &output),
        Action::Seal {
            description,
            signature,
            key,
            output,
        } => seal(&description, &signature, key, &output),
        Action::Verify { key, release } => verify(key, &release),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn at(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |error| format!("{}: {error}", path.display())
}

fn measure(path: &Path) -> Result<Package> {
    let platform = match path.extension().and_then(|extension| extension.to_str()) {
        Some("msi") => Platform::Windows,
        Some("deb") => Platform::Debian,
        Some("rpm") => Platform::RedHat,
        _ => return Err(format!("{} is no installer", path.display())),
    };
    let mut file = std::fs::File::open(path).map_err(at(path))?;
    let mut hash = Context::new(&SHA256);
    let (mut size, mut buffer) = (0, vec![0; 1 << 20]);
    loop {
        let read = file.read(&mut buffer).map_err(at(path))?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
        size += read as u64;
    }
    if size > MAX_PACKAGE {
        return Err(format!("{} is too large", path.display()));
    }
    let name = path.file_name().and_then(|name| name.to_str());
    Ok(Package {
        platform,
        name: name.ok_or("an installer has an unusable name")?.to_owned(),
        size,
        sha256: hex::encode(hash.finish()),
    })
}

fn describe(
    version: Version,
    rollback_to: Version,
    created_at: String,
    packages: &[PathBuf],
    output: &Path,
) -> Result<()> {
    let packages = packages
        .iter()
        .map(|path| measure(path))
        .collect::<Result<_>>()?;
    let release = Release::new(version, rollback_to, created_at, packages)
        .map_err(|error| error.to_string())?;
    let text = serde_json::to_string(&release).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(output).map_err(at(output))?;
    for (name, bytes) in [
        ("release.json", text.clone().into_bytes()),
        ("release.to-sign", to_sign(&text)),
    ] {
        let path = output.join(name);
        std::fs::write(&path, bytes).map_err(at(&path))?;
    }
    println!("{text}");
    Ok(())
}

fn seal(description: &Path, signature: &Path, key: Key, output: &Path) -> Result<()> {
    let text = std::fs::read_to_string(description).map_err(at(description))?;
    let signature = std::fs::read(signature).map_err(at(signature))?;
    let signed = Signed::new(text, &signature);
    let release = signed.open(&[key]).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec(&signed).map_err(|error| error.to_string())?;
    std::fs::write(output, bytes).map_err(at(output))?;
    println!("{} {}", output.display(), release.version);
    Ok(())
}

fn verify(key: Key, path: &Path) -> Result<()> {
    let text = std::fs::read(path).map_err(at(path))?;
    let release = Signed::parse(&text)
        .and_then(|signed| signed.open(&[key]))
        .map_err(|error| error.to_string())?;
    for package in &release.packages {
        let found = measure(&path.with_file_name(&package.name))?;
        if found != *package {
            return Err(format!("{} is not the one the release names", package.name));
        }
        println!("ok  {}", package.name);
    }
    println!(
        "MIDAS agent {} of {}; devices may return to {}",
        release.version, release.created_at, release.rollback_to
    );
    Ok(())
}
