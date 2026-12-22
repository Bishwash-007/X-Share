//! # xshare-cli (development only)
//!
//! Command-line peers for exercising the Rust core before any UI exists.
//! Not shipped. Contains no protocol, crypto, or transfer logic: it parses
//! arguments, prompts the user, renders progress, and calls the library crates.
//!
//! Since T-004 every connection is TLS 1.3 with mutual key authentication.
//! Since T-005 receivers announce themselves over mDNS while listening, and
//! senders can pick a device by name or ID prefix (`--device`). Discovery is
//! only a hint: the TLS key must match the announced device ID.
//! The device key lives in the OS keychain (service `dev.xshare.cli`), and
//! trusted peers are pinned in `~/.xshare-cli/<profile>/trusted-devices.json`
//! (public keys only; override the base directory with `XSHARE_CLI_HOME`).

use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::{Args, Parser, Subcommand};
use tokio::sync::watch;
use xshare_discovery::{Announcement, DiscoveredDevice, Discovery, DiscoveryEvent, NetworkHealth};
use xshare_identity::{
    DeviceId, DeviceIdentity, MemorySecretStore, OsKeyringStore, SecretStore, TrustState,
    TrustStore, load_or_create_identity, pairing, spki_from_cert,
};
use xshare_transfer::{
    CancellationToken, Decision, Direction, ErrorCode, InboundKind, IncomingOffer, LocalPeer,
    Origin, PairingOutcome, PairingPrompt, Platform, Progress, RejectReason, Tracker,
    TransferConfig, accept_inbound, pair_initiate, pair_respond, prepare_sources, send,
};
use xshare_transport::tls::{SecureConnection, connect, connect_any};
use xshare_transport::{DEFAULT_CONNECT_TIMEOUT, TlsContext, TlsListener};

const DEFAULT_LISTEN: &str = "0.0.0.0:47800";
const DEFAULT_BROWSE_SECS: u64 = 5;
const KEYCHAIN_SERVICE: &str = "dev.xshare.cli";

#[derive(Parser)]
#[command(
    name = "xshare-cli",
    version,
    about = "XShare development peers (TLS 1.3, key-pinned identities)"
)]
struct Cli {
    #[command(flatten)]
    common: Common,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show or reset this profile's device identity.
    Identity {
        #[command(subcommand)]
        action: IdentityAction,
    },
    /// List, forget, or block paired devices.
    Peers {
        #[command(subcommand)]
        action: PeersAction,
    },
    /// List XShare devices announcing on the local network.
    Discover {
        /// Seconds to listen for announcements.
        #[arg(long, default_value_t = DEFAULT_BROWSE_SECS)]
        timeout: u64,
    },
    /// Pair with another device by comparing a 6-digit code.
    Pair {
        #[command(flatten)]
        target: Target,
        /// Wait for a device to connect and pair (default address 0.0.0.0:47800).
        #[arg(long, num_args = 0..=1, default_missing_value = DEFAULT_LISTEN,
              conflicts_with_all = ["to", "device"])]
        listen: Option<SocketAddr>,
        /// Do not announce on the network while listening.
        #[arg(long)]
        no_announce: bool,
    },
    /// Wait for one incoming transfer and save it into a directory.
    Receive {
        /// Existing directory to save files into.
        #[arg(long)]
        dir: PathBuf,
        /// Address to listen on (127.0.0.1:… for this machine only).
        #[arg(long, default_value = DEFAULT_LISTEN)]
        listen: SocketAddr,
        /// Do not announce on the network while listening.
        #[arg(long)]
        no_announce: bool,
        /// Refuse transfers from unpaired devices (replies PAIRING_REQUIRED).
        #[arg(long)]
        trusted_only: bool,
        /// DEVELOPMENT ONLY: accept without prompting (for scripted tests).
        #[arg(long)]
        dev_auto_accept: bool,
    },
    /// Send one or more files to a listening receiver.
    Send {
        #[command(flatten)]
        target: Target,
        /// Send to an unpaired receiver without asking (scripted tests).
        #[arg(long)]
        allow_unverified: bool,
        /// Files to send (no directories yet).
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
}

/// Who to connect to: a discovered device or a manual address.
#[derive(Args)]
struct Target {
    /// Manual address of the peer (fallback when discovery is unavailable).
    #[arg(long)]
    to: Option<SocketAddr>,
    /// Discovered device: display name or device-ID prefix (see `discover`).
    #[arg(long, conflicts_with = "to")]
    device: Option<String>,
}

#[derive(Subcommand)]
enum IdentityAction {
    /// Print the device ID (creating the identity on first use).
    Show,
    /// Delete the private key. Paired devices will no longer recognize you.
    Reset {
        /// Confirm the deletion.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum PeersAction {
    /// List paired and blocked devices.
    List,
    /// Remove all trust for a device (by device-ID prefix).
    Forget {
        /// Device-ID prefix.
        id: String,
    },
    /// Block a paired device (by device-ID prefix).
    Block {
        /// Device-ID prefix.
        id: String,
    },
}

#[derive(Args)]
struct Common {
    /// Display name announced to peers (not authenticated).
    #[arg(long, global = true, default_value = "xshare-cli")]
    name: String,
    /// Independent identity + trust store, e.g. to run two peers on one machine.
    #[arg(long, global = true, default_value = "default", value_parser = parse_profile)]
    profile: String,
    /// Use a throwaway in-memory key instead of the OS keychain. Peers cannot
    /// recognize you next time. For tests on machines without a keychain.
    #[arg(long, global = true)]
    ephemeral_identity: bool,
}

fn parse_profile(s: &str) -> Result<String, String> {
    let ok = !s.is_empty()
        && s.len() <= 32
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    ok.then(|| s.to_owned())
        .ok_or_else(|| "profile must be 1-32 characters of [A-Za-z0-9_-]".into())
}

/// Everything a command needs about this device.
struct Me {
    identity: DeviceIdentity,
    tls: TlsContext,
    peer: LocalPeer,
    trust: TrustStore,
}

impl Common {
    fn key_name(&self) -> String {
        format!("identity-key-v1/{}", self.profile)
    }

    fn secret_store(&self) -> Box<dyn SecretStore> {
        if self.ephemeral_identity {
            Box::new(MemorySecretStore::default())
        } else {
            Box::new(OsKeyringStore::new(KEYCHAIN_SERVICE))
        }
    }

    fn trust_path(&self) -> Result<PathBuf, String> {
        let base = match std::env::var_os("XSHARE_CLI_HOME") {
            Some(dir) => PathBuf::from(dir),
            None => std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(|home| PathBuf::from(home).join(".xshare-cli"))
                .ok_or("cannot find a home directory; set XSHARE_CLI_HOME")?,
        };
        Ok(base.join(&self.profile).join("trusted-devices.json"))
    }

    fn load(&self) -> Result<Me, String> {
        let store = self.secret_store();
        let (identity, created) =
            load_or_create_identity(store.as_ref(), &self.key_name()).map_err(|e| e.to_string())?;
        if created {
            eprintln!(
                "created a new device identity {} ({})",
                identity.device_id().short_fingerprint(),
                if self.ephemeral_identity {
                    "ephemeral, not saved"
                } else {
                    "private key saved in the OS keychain"
                }
            );
        }
        let tls = TlsContext::new(identity.cert_der(), identity.private_key_pkcs8())
            .map_err(|e| e.to_string())?;
        let trust = TrustStore::open(&self.trust_path()?).map_err(|e| e.to_string())?;
        let peer = LocalPeer {
            device_id: identity.device_id().to_string(),
            display_name: self.name.clone(),
            platform: current_platform(),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
        };
        Ok(Me {
            identity,
            tls,
            peer,
            trust,
        })
    }
}

fn current_platform() -> Platform {
    match std::env::consts::OS {
        "macos" => Platform::MacOs,
        "windows" => Platform::Windows,
        "linux" => Platform::Linux,
        "android" => Platform::Android,
        "ios" => Platform::Ios,
        _ => Platform::Unknown,
    }
}

/// The peer as proven by TLS: its key, the ID derived from it, and our trust.
struct Authenticated {
    spki: Vec<u8>,
    id: DeviceId,
    trust: TrustState,
    config: TransferConfig,
}

fn authenticate(me: &Me, conn: &SecureConnection) -> Result<Authenticated, String> {
    let spki = spki_from_cert(&conn.peer_certificate).map_err(|e| e.to_string())?;
    let id = DeviceId::from_spki(&spki);
    let trust = me.trust.trust_of(&id);
    let config = TransferConfig {
        peer_device_id: Some(id.to_string()),
        ..TransferConfig::default()
    };
    Ok(Authenticated {
        spki,
        id,
        trust,
        config,
    })
}

/// How a peer is described to the user. Unpaired names are shown as claims.
fn describe(me: &Me, auth: &Authenticated, claimed_name: Option<&str>) -> String {
    let fp = auth.id.short_fingerprint();
    match auth.trust {
        TrustState::Trusted => {
            let name = me
                .trust
                .list()
                .find(|r| r.device_id == auth.id)
                .map_or("?", |r| r.display_name.as_str());
            format!("paired device {name:?} [{fp}]")
        }
        TrustState::Blocked => format!("BLOCKED device [{fp}]"),
        TrustState::Unknown | TrustState::Pairing => match claimed_name {
            Some(n) => format!("UNVERIFIED device calling itself {n:?} [{fp}]"),
            None => format!("UNVERIFIED device [{fp}]"),
        },
    }
}

/// Warns when an unpaired key uses the name of a paired device: a reinstall,
/// or an impostor. Never treated as the same device.
fn warn_if_name_reused(me: &Me, auth: &Authenticated, claimed_name: &str) {
    if auth.trust != TrustState::Trusted
        && let Some(r) = me.trust.list().find(|r| r.display_name == claimed_name)
    {
        eprintln!(
            "WARNING: {claimed_name:?} was paired with a DIFFERENT key [{}]. This may be a \
             reinstall or an impostor. It is treated as a new, unverified device; re-pair to trust it.",
            r.device_id.short_fingerprint()
        );
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let cancel = CancellationToken::new();
    let on_ctrl_c = cancel.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            eprintln!("\ncancelling…");
            on_ctrl_c.cancel();
        }
    });
    let common = &cli.common;
    let result = match cli.command {
        Command::Identity { action } => run_identity(common, action),
        Command::Peers { action } => run_peers(common, action),
        Command::Discover { timeout } => run_discover(common, timeout).await,
        Command::Pair {
            target,
            listen,
            no_announce,
        } => run_pair(common, target, listen, !no_announce, cancel).await,
        Command::Send {
            target,
            allow_unverified,
            files,
        } => run_send(common, target, allow_unverified, files, cancel).await,
        Command::Receive {
            dir,
            listen,
            no_announce,
            trusted_only,
            dev_auto_accept,
        } => {
            run_receive(
                common,
                dir,
                listen,
                !no_announce,
                trusted_only,
                dev_auto_accept,
                cancel,
            )
            .await
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run_identity(common: &Common, action: IdentityAction) -> Result<(), String> {
    match action {
        IdentityAction::Show => {
            let me = common.load()?;
            println!("device id:   {}", me.identity.device_id());
            println!(
                "fingerprint: {}",
                me.identity.device_id().short_fingerprint()
            );
            println!("profile:     {}", common.profile);
            println!("trust store: {}", common.trust_path()?.display());
            Ok(())
        }
        IdentityAction::Reset { yes } => {
            if !yes {
                return Err("this deletes the private key; re-run with --yes to confirm".into());
            }
            common
                .secret_store()
                .delete(&common.key_name())
                .map_err(|e| e.to_string())?;
            println!("identity key deleted; a new one is created on next use");
            Ok(())
        }
    }
}

fn run_peers(common: &Common, action: PeersAction) -> Result<(), String> {
    let mut trust = TrustStore::open(&common.trust_path()?).map_err(|e| e.to_string())?;
    let find = |trust: &TrustStore, prefix: &str| {
        trust
            .find_by_prefix(prefix)
            .map(|r| r.device_id.clone())
            .ok_or_else(|| format!("no single device matches {prefix:?}"))
    };
    match action {
        PeersAction::List => {
            let mut any = false;
            for r in trust.list() {
                any = true;
                println!(
                    "{:?}\t{}\t{:?}\t{}",
                    r.state,
                    r.device_id.short_fingerprint(),
                    r.display_name,
                    r.device_id
                );
            }
            if !any {
                println!("no paired devices");
            }
        }
        PeersAction::Forget { id } => {
            let id = find(&trust, &id)?;
            trust.forget(&id).map_err(|e| e.to_string())?;
            println!("forgot {}", id.short_fingerprint());
        }
        PeersAction::Block { id } => {
            let id = find(&trust, &id)?;
            trust.block(&id).map_err(|e| e.to_string())?;
            println!("blocked {}", id.short_fingerprint());
        }
    }
    Ok(())
}

async fn prompt_yes(question: String) -> bool {
    let answer = tokio::task::spawn_blocking(move || {
        eprint!("{question} [y/N] ");
        let _ = std::io::stderr().flush();
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map(|_| line)
    })
    .await;
    matches!(answer, Ok(Ok(line)) if matches!(line.trim(), "y" | "Y" | "yes"))
}

/// Accepts connections until one comes from a device that is not blocked.
async fn accept_unblocked(
    me: &Me,
    listener: &TlsListener,
    cancel: &CancellationToken,
) -> Result<(SecureConnection, Authenticated), String> {
    loop {
        let conn = tokio::select! {
            r = listener.accept() => r,
            () = cancel.cancelled() => return Err("cancelled".into()),
        };
        let conn = match conn {
            Ok(c) => c,
            Err(e) => {
                eprintln!("rejected a connection: {e}");
                continue;
            }
        };
        let auth = authenticate(me, &conn)?;
        if auth.trust == TrustState::Blocked {
            eprintln!(
                "closed a connection from blocked device [{}]",
                auth.id.short_fingerprint()
            );
            continue;
        }
        return Ok((conn, auth));
    }
}

async fn ask_pairing(prompt: PairingPrompt) -> bool {
    eprintln!(
        "\nPairing with a device calling itself {:?} ({:?}).\n\n    Code:  {} {}\n",
        prompt.peer.display_name,
        prompt.peer.platform,
        &prompt.code[..3],
        &prompt.code[3..]
    );
    prompt_yes("Does the other device show exactly this code?".into()).await
}

async fn run_pair(
    common: &Common,
    target: Target,
    listen: Option<SocketAddr>,
    announce: bool,
    cancel: CancellationToken,
) -> Result<(), String> {
    let mut me = common.load()?;
    let initiating = listen.is_none();
    let (conn, auth) = match listen {
        None => {
            let (conn, auth) = connect_target(&me, &target).await?;
            if auth.trust == TrustState::Blocked {
                return Err("that device is blocked; `peers forget` it first".into());
            }
            (conn, auth)
        }
        Some(addr) => {
            let listener = TlsListener::bind(addr, &me.tls)
                .await
                .map_err(|e| e.to_string())?;
            let _announced = Announced::start(&me, &listener, announce, "pair").await;
            accept_unblocked(&me, &listener, &cancel).await?
        }
    };
    if auth.trust == TrustState::Trusted {
        eprintln!(
            "note: {} is already paired; pairing again",
            describe(&me, &auth, None)
        );
    }
    let code = pairing::code_from_secret(&conn.pairing_secret);
    let outcome = if initiating {
        pair_initiate(
            conn.reader,
            conn.writer,
            &me.peer,
            &auth.config,
            &code,
            ask_pairing,
            cancel,
        )
        .await
    } else {
        pair_respond(
            conn.reader,
            conn.writer,
            &me.peer,
            &auth.config,
            &code,
            ask_pairing,
            cancel,
        )
        .await
    }
    .map_err(|e| e.to_string())?;
    match outcome {
        PairingOutcome::Paired(peer) => {
            me.trust
                .trust(&auth.spki, &peer.display_name)
                .map_err(|e| e.to_string())?;
            println!(
                "paired with {:?} [{}]",
                peer.display_name,
                auth.id.short_fingerprint()
            );
            Ok(())
        }
        PairingOutcome::Declined { by } => Err(match by {
            Origin::Local => "pairing declined here; nothing was saved".into(),
            Origin::Peer => "the other device declined; nothing was saved".into(),
        }),
    }
}

async fn run_send(
    common: &Common,
    target: Target,
    allow_unverified: bool,
    files: Vec<PathBuf>,
    cancel: CancellationToken,
) -> Result<(), String> {
    let mut me = common.load()?;
    let sources = prepare_sources(&files).await.map_err(|e| e.to_string())?;
    let (conn, auth) = connect_target(&me, &target).await?;
    eprintln!("connected to {}", describe(&me, &auth, None));
    match auth.trust {
        TrustState::Blocked => return Err("refusing to send to a blocked device".into()),
        TrustState::Trusted => {}
        TrustState::Unknown | TrustState::Pairing => {
            if allow_unverified {
                eprintln!("WARNING: sending to an unverified device (--allow-unverified)");
            } else if !prompt_yes(
                "This device is not paired, so it may not be who you think. Send anyway?".into(),
            )
            .await
            {
                return Err("not sent; pair first with `xshare-cli pair`".into());
            }
        }
    }
    eprintln!("waiting for the receiver to accept…");
    let tracker = Tracker::detached_with_cancel(Direction::Send, cancel);
    let printer = tokio::spawn(render_progress(tracker.subscribe_progress(), "sent"));
    let result = send(
        conn.reader,
        conn.writer,
        &me.peer,
        sources,
        auth.config.clone(),
        &tracker,
    )
    .await;
    let state = tracker.state();
    drop(tracker);
    let _ = printer.await;
    eprintln!("transfer {state}");
    let outcome = result.map_err(|e| e.to_string())?;
    let _ = me.trust.touch(&auth.id);
    println!(
        "done: {} file(s), {} sent to {} and confirmed by the receiver",
        outcome.files,
        human(outcome.bytes),
        describe(&me, &auth, Some(&outcome.peer.display_name))
    );
    Ok(())
}

async fn run_receive(
    common: &Common,
    dir: PathBuf,
    listen: SocketAddr,
    announce: bool,
    trusted_only: bool,
    auto_accept: bool,
    cancel: CancellationToken,
) -> Result<(), String> {
    let mut me = common.load()?;
    if auto_accept {
        eprintln!("WARNING: --dev-auto-accept: incoming transfers are accepted without asking.");
    }
    let listener = TlsListener::bind(listen, &me.tls)
        .await
        .map_err(|e| e.to_string())?;
    eprintln!("saving into {}", dir.display());
    let announced = Announced::start(&me, &listener, announce, "receive").await;
    // One transfer per run. A connection that ends before asking for a
    // transfer (e.g. another device's "connect by address" key check) or that
    // asks to pair does not use up the run.
    let (auth, inbound) = loop {
        let (conn, auth) = accept_unblocked(&me, &listener, &cancel).await?;
        let from = conn.peer_addr;
        match accept_inbound(conn.reader, conn.writer, &me.peer, &auth.config, &cancel).await {
            Ok(inbound) if inbound.kind() == InboundKind::Transfer => {
                eprintln!("connection from {from}");
                break (auth, inbound);
            }
            Ok(_) => {
                eprintln!("ignored a pairing request from {from}: use `pair --listen` to pair")
            }
            Err(e) if e.code == ErrorCode::Cancelled => return Err("cancelled".into()),
            Err(e) => eprintln!(
                "connection from {from} ended before a transfer request ({e}); still listening"
            ),
        }
    };
    // Stop announcing as soon as a transfer is under way.
    announced.stop().await;
    let tracker = Tracker::detached_with_cancel(Direction::Receive, cancel);
    let printer = tokio::spawn(render_progress(tracker.subscribe_progress(), "received"));
    let result = {
        let me_ref = &me;
        let auth_ref = &auth;
        let decide = move |offer: IncomingOffer| async move {
            let who = describe(me_ref, auth_ref, Some(&offer.peer.display_name));
            warn_if_name_reused(me_ref, auth_ref, &offer.peer.display_name);
            if trusted_only && auth_ref.trust != TrustState::Trusted {
                eprintln!("refused {who}: --trusted-only (asked the sender to pair first)");
                return Decision::RequirePairing;
            }
            ask(offer, who, auto_accept).await
        };
        inbound
            .receive(&me.peer, &dir, auth.config.clone(), decide, &tracker)
            .await
    };
    let state = tracker.state();
    drop(tracker);
    let _ = printer.await;
    eprintln!("transfer {state}");
    let outcome = result.map_err(|e| e.to_string())?;
    let _ = me.trust.touch(&auth.id);
    for f in &outcome.files {
        println!("saved {} ({})", f.path.display(), human(f.size));
    }
    println!(
        "done: {} file(s), {} verified (SHA-256)",
        outcome.files.len(),
        human(outcome.bytes)
    );
    Ok(())
}

/// Announces this device while it listens (ADR-005: only while ready to
/// receive) and prints how to connect manually.
struct Announced {
    discovery: Option<Discovery>,
    ad: Option<xshare_discovery::Advertisement>,
}

impl Announced {
    async fn start(me: &Me, listener: &TlsListener, announce: bool, purpose: &str) -> Self {
        let none = Self {
            discovery: None,
            ad: None,
        };
        let Ok(bound) = listener.local_addr() else {
            return none;
        };
        let fp = me.identity.device_id().short_fingerprint();
        eprintln!(
            "listening on {bound} for {purpose} as {:?} [{fp}]",
            me.peer.display_name
        );
        if bound.ip().is_loopback() {
            eprintln!(
                "(listening on loopback only: not announced; others on this machine can use --to {bound})"
            );
            return none;
        }
        let discovery = match Discovery::start() {
            Ok(d) => d,
            Err(e) => {
                eprintln!("discovery unavailable ({e}); peers must connect manually");
                return none;
            }
        };
        let health = discovery.health().await;
        print_manual_endpoints(&health, bound.port(), &fp);
        if !announce {
            eprintln!("not announcing (--no-announce)");
            return none;
        }
        if !matches!(health, NetworkHealth::Ready { .. }) {
            eprintln!("{}", health_advice(&health));
        }
        let ann = Announcement {
            device_id: me.identity.device_id().to_string(),
            display_name: me.peer.display_name.clone(),
            platform: me.peer.platform,
            port: bound.port(),
        };
        match discovery.advertise(&ann) {
            Ok(ad) => {
                eprintln!("announcing on the local network (stops when this command ends)");
                Self {
                    discovery: Some(discovery),
                    ad: Some(ad),
                }
            }
            Err(e) => {
                eprintln!("could not announce ({e}); peers must connect manually");
                none
            }
        }
    }

    async fn stop(mut self) {
        if let Some(ad) = self.ad.take() {
            ad.withdraw().await;
        }
        drop(self.discovery.take());
    }
}

fn print_manual_endpoints(health: &NetworkHealth, port: u16, fp: &str) {
    if let NetworkHealth::Ready { addresses, .. } = health {
        let endpoints: Vec<String> = addresses
            .iter()
            .map(|ip| SocketAddr::new(*ip, port).to_string())
            .collect();
        if !endpoints.is_empty() {
            eprintln!(
                "manual connection: --to {} (expect fingerprint {fp})",
                endpoints.join(" or --to ")
            );
        }
    }
}

fn health_advice(health: &NetworkHealth) -> String {
    match health {
        NetworkHealth::Ready { .. } => "No XShare device answered. Check that the other device is \
            running `receive` (or `pair --listen`) on the same network. Guest Wi-Fi with client \
            isolation, VPNs, separate subnets/VLANs, or a firewall blocking UDP 5353 also prevent \
            discovery."
            .into(),
        NetworkHealth::NoNetwork => {
            "This computer is not connected to a network, so nearby devices cannot be discovered."
                .into()
        }
        NetworkHealth::MulticastUnavailable { detail } => format!(
            "Local-network discovery is blocked on this computer ({detail}). Allow xshare-cli \
             through the firewall (UDP 5353 and its TCP port); on macOS also allow Local Network \
             access."
        ),
    }
}

const MANUAL_HINT: &str = "Connect manually instead: on the receiver, note the \"manual connection\" \
address it prints, then run `xshare-cli send --to <ip:port> FILE`. The connection is still \
encrypted and key-authenticated; compare the fingerprint, or pair first.";

/// Browses until the deadline, returning the latest record per device.
async fn browse_for(
    me: &Me,
    secs: u64,
    stop_early: impl Fn(&DiscoveredDevice) -> bool,
) -> Result<(Vec<DiscoveredDevice>, NetworkHealth), String> {
    let discovery = Discovery::start().map_err(|e| e.to_string())?;
    let health = discovery.health().await;
    let mut browser = discovery
        .browse(Some(me.identity.device_id().as_str()))
        .map_err(|e| e.to_string())?;
    let mut found: Vec<DiscoveredDevice> = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    loop {
        let ev = tokio::select! {
            ev = browser.next() => ev,
            () = tokio::time::sleep_until(deadline) => break,
        };
        match ev {
            None => break,
            Some(DiscoveryEvent::Found(d)) => {
                let hit = stop_early(&d);
                found.retain(|x| x.device_id != d.device_id);
                found.push(d);
                if hit {
                    break;
                }
            }
            Some(DiscoveryEvent::Lost { device_id }) => found.retain(|x| x.device_id != device_id),
            Some(DiscoveryEvent::Ignored { instance, reason }) => {
                eprintln!("ignored a malformed announcement {instance:?}: {reason}");
            }
            Some(DiscoveryEvent::NetworkChanged) => eprintln!("network changed; still looking…"),
        }
    }
    found.sort_by(|a, b| a.display_name.cmp(&b.display_name));
    Ok((found, health))
}

fn trust_label(me: &Me, device_id: &str) -> &'static str {
    match DeviceId::parse(device_id).map(|id| me.trust.trust_of(&id)) {
        Some(TrustState::Trusted) => "paired",
        Some(TrustState::Blocked) => "BLOCKED",
        _ => "unverified",
    }
}

async fn run_discover(common: &Common, secs: u64) -> Result<(), String> {
    let me = common.load()?;
    eprintln!("looking for XShare devices for {secs} s…");
    let (found, health) = browse_for(&me, secs, |_| false).await?;
    if found.is_empty() {
        return Err(format!(
            "no devices found. {}\n{MANUAL_HINT}",
            health_advice(&health)
        ));
    }
    for d in &found {
        println!(
            "{}\t{:?}\t{}\t{}{}\t{}",
            &d.device_id[..16],
            d.display_name,
            d.platform.as_str(),
            trust_label(&me, &d.device_id),
            if d.compatible {
                ""
            } else {
                " (incompatible version)"
            },
            d.addresses
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    eprintln!("names and addresses are unverified until you connect");
    Ok(())
}

/// Resolves `--device` through discovery, or uses `--to`, then connects and
/// authenticates. A discovered device must present the key it announced.
async fn connect_target(
    me: &Me,
    target: &Target,
) -> Result<(SecureConnection, Authenticated), String> {
    if let Some(addr) = target.to {
        let conn = connect(&me.tls, addr, DEFAULT_CONNECT_TIMEOUT)
            .await
            .map_err(|e| format!("{e}\n{MANUAL_HINT}"))?;
        let auth = authenticate(me, &conn)?;
        return Ok((conn, auth));
    }
    let Some(query) = target.device.as_deref() else {
        return Err("give --device <name or id prefix> (see `discover`) or --to <ip:port>".into());
    };
    let matches = |d: &DiscoveredDevice| d.display_name == query || d.device_id.starts_with(query);
    eprintln!("looking for {query:?} on the local network…");
    let (found, health) =
        browse_for(me, 10, |d| matches(d) && d.device_id.starts_with(query)).await?;
    let candidates: Vec<&DiscoveredDevice> = found.iter().filter(|d| matches(d)).collect();
    let device = match candidates.as_slice() {
        [] => {
            return Err(format!(
                "no device matching {query:?} was found. {}\n{MANUAL_HINT}",
                health_advice(&health)
            ));
        }
        [one] => *one,
        many => {
            let list: Vec<String> = many
                .iter()
                .map(|d| format!("  {} {:?}", &d.device_id[..16], d.display_name))
                .collect();
            return Err(format!(
                "{query:?} matches several devices; use an ID prefix:\n{}",
                list.join("\n")
            ));
        }
    };
    if !device.compatible {
        return Err(format!(
            "{:?} speaks protocol {:?}, which this version does not support",
            device.display_name, device.protocol_majors
        ));
    }
    let conn = connect_any(&me.tls, &device.addresses, DEFAULT_CONNECT_TIMEOUT)
        .await
        .map_err(|e| {
            format!(
                "could not reach {:?}: {e}\n{MANUAL_HINT}",
                device.display_name
            )
        })?;
    let auth = authenticate(me, &conn)?;
    if auth.id.as_str() != device.device_id {
        return Err(format!(
            "the device at {} presented key {} but the announcement claimed {}: the announcement \
             was spoofed or stale. Not connecting.",
            conn.peer_addr,
            auth.id.short_fingerprint(),
            &device.device_id[..16]
        ));
    }
    Ok((conn, auth))
}

async fn ask(offer: IncomingOffer, who: String, auto_accept: bool) -> Decision {
    eprintln!(
        "\nIncoming transfer from {who} ({:?}): {} file(s), {}",
        offer.peer.platform,
        offer.files.len(),
        human(offer.total_bytes)
    );
    for f in offer.files.iter().take(20) {
        eprintln!("  {} ({})", f.relative_path, human(f.size));
    }
    if offer.files.len() > 20 {
        eprintln!("  … and {} more", offer.files.len() - 20);
    }
    if auto_accept {
        eprintln!("auto-accepted (--dev-auto-accept)");
        return Decision::Accept;
    }
    if prompt_yes("Accept?".into()).await {
        Decision::Accept
    } else {
        Decision::Reject(RejectReason::Declined)
    }
}

async fn render_progress(mut rx: watch::Receiver<Progress>, verb: &'static str) {
    let start = Instant::now();
    let mut last = Instant::now() - Duration::from_secs(1);
    let mut shown = false;
    while rx.changed().await.is_ok() {
        let p = *rx.borrow_and_update();
        let finished = p.bytes_done == p.bytes_total && p.files_done == p.files_total;
        if last.elapsed() < Duration::from_millis(200) && !finished {
            continue;
        }
        last = Instant::now();
        if p.bytes_total == 0 && p.files_total == 0 {
            continue;
        }
        let secs = start.elapsed().as_secs_f64().max(0.001);
        let pct = (p.bytes_done * 100)
            .checked_div(p.bytes_total)
            .unwrap_or(100);
        eprint!(
            "\r{verb} {} / {} ({pct}%), files {}/{}, {}/s   ",
            human(p.bytes_done),
            human(p.bytes_total),
            p.files_done,
            p.files_total,
            human((p.bytes_done as f64 / secs) as u64)
        );
        shown = true;
    }
    if shown {
        eprintln!();
    }
}

fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}
