// SPDX-License-Identifier: MIT OR Apache-2.0
//! A small SSH server for the unit tests of the broker (test code only).
//!
//! It plays the host side of the transport (RFC 4253) with the five key exchange methods of 4.22,
//! the service `ssh-userauth` (it accepts each `publickey` request), and session channels with
//! `exec` (it answers `ok` and `exit-status` 0). It uses the packet layer of the broker for its
//! own two directions and `ring` and `ml-kem` for the key exchange, with its own lines for K and
//! for the key derivation. A real OpenSSH client checks it in `testserver_openssh` of this folder:
//! so the wire form of the hybrid method that the broker reads is the form that OpenSSH writes.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};

use ml_kem::{EncapsulationKey, Key, MlKem768};
use pupitre_core::run::KexMethod;
use ring::agreement;
use ring::digest;
use ring::rand::{SecureRandom, SystemRandom};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use super::cipher::DirectionKey;
use super::kex::{Hash, MSG_KEX_ECDH_INIT, MSG_KEX_ECDH_REPLY, MSG_KEXINIT, MSG_NEWKEYS, STRICT_CLIENT, STRICT_SERVER};
use super::transport::{PacketReader, PacketWriter};
use crate::signer::keys::tests::HostPair;
use crate::signer::wire::{Reader, Writer};

/// The version line of the test server, with no line end.
pub(crate) const SERVER_VERSION: &[u8] = b"SSH-2.0-TestServer";

/// What the server does.
#[derive(Debug, Clone)]
pub(crate) struct ServerConfig {
    /// The methods that the server has, in its order.
    pub methods: Vec<KexMethod>,
    /// A proxy between the broker and the host removes `mlkem768x25519-sha256` from the list of
    /// each side. The host still has the method in its own list.
    pub proxy_hides_pq: bool,
    /// The count of key exchanges that the server starts after the authentication.
    pub rekeys: usize,
}

impl ServerConfig {
    /// A server with these methods and no proxy.
    pub(crate) fn with(methods: &[KexMethod]) -> ServerConfig {
        ServerConfig { methods: methods.to_vec(), proxy_hides_pq: false, rekeys: 0 }
    }
}

/// What the server saw.
#[derive(Debug, Default)]
pub(crate) struct ServerLog {
    /// The method of each key exchange that the server finished, in order.
    pub methods: Vec<KexMethod>,
    /// The commands of the `exec` requests.
    pub commands: Vec<String>,
    /// The count of `publickey` authentication requests.
    pub auth_requests: usize,
    /// The count of connections that the server accepted.
    pub connections: usize,
}

/// A server on `127.0.0.1` with a port that the system chose.
pub(crate) struct TestServer {
    /// The address.
    pub addr: SocketAddr,
    /// The host key.
    pub host: Arc<HostPair>,
    /// What the server saw.
    pub log: Arc<Mutex<ServerLog>>,
    task: JoinHandle<()>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl TestServer {
    /// Start a server. The host key is new.
    pub(crate) async fn start(config: ServerConfig) -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let host = Arc::new(HostPair::new());
        let log = Arc::new(Mutex::new(ServerLog::default()));
        let task = {
            let (host, log) = (host.clone(), log.clone());
            tokio::spawn(async move {
                loop {
                    let Ok((stream, _)) = listener.accept().await else { return };
                    log.lock().unwrap_or_else(PoisonError::into_inner).connections += 1;
                    let (config, host, log) = (config.clone(), host.clone(), log.clone());
                    tokio::spawn(async move {
                        let _ = serve(stream, config, host, log).await;
                    });
                }
            })
        };
        TestServer { addr, host, log, task }
    }

    /// The methods of the finished key exchanges.
    pub(crate) fn methods(&self) -> Vec<KexMethod> {
        self.log.lock().unwrap_or_else(PoisonError::into_inner).methods.clone()
    }
}

/// The key exchange kinds: Q_S and K for the string Q_C of the client. `mlkem_m` is the message
/// of the ML-KEM encapsulation: a fixed message gives a fixed cipher text.
pub(crate) fn server_values(method: KexMethod, q_c: &[u8], mlkem_m: Option<[u8; 32]>) -> (Vec<u8>, Vec<u8>) {
    let rng = SystemRandom::new();
    let (curve, x_part) = match method {
        KexMethod::Mlkem768X25519Sha256 => {
            assert_eq!(q_c.len(), 1184 + 32, "Q_C of the hybrid method has 1216 bytes");
            (&agreement::X25519, &q_c[1184..])
        }
        KexMethod::EcdhSha2Nistp256 => (&agreement::ECDH_P256, q_c),
        KexMethod::EcdhSha2Nistp384 => (&agreement::ECDH_P384, q_c),
        _ => (&agreement::X25519, q_c),
    };
    let private = agreement::EphemeralPrivateKey::generate(curve, &rng).unwrap();
    let x_public = private.compute_public_key().unwrap().as_ref().to_vec();
    let peer = agreement::UnparsedPublicKey::new(curve, x_part);
    let x_secret = agreement::agree_ephemeral(private, &peer, |k| k.to_vec()).unwrap();
    let mut k = Writer::new();
    if method == KexMethod::Mlkem768X25519Sha256 {
        let key: Key<EncapsulationKey<MlKem768>> = q_c[..1184].try_into().unwrap();
        let ek = EncapsulationKey::<MlKem768>::new(&key).unwrap();
        let mut m = mlkem_m.unwrap_or([0; 32]);
        if mlkem_m.is_none() {
            rng.fill(&mut m).unwrap();
        }
        let (cipher, mlkem_secret) = ek.encapsulate_deterministic(&m.into());
        let hashed = digest::digest(&digest::SHA256, &[mlkem_secret.as_slice(), &x_secret].concat());
        k.string(hashed.as_ref());
        (cipher.iter().copied().chain(x_public).collect(), k.into_bytes())
    } else {
        k.mpint_positive(&x_secret);
        (x_public, k.into_bytes())
    }
}

/// The hash of a method.
pub(crate) fn hash_of(method: KexMethod) -> Hash {
    if method == KexMethod::EcdhSha2Nistp384 { Hash::Sha384 } else { Hash::Sha256 }
}

/// H of RFC 4253, 8, with the texts of the server.
pub(crate) fn exchange_hash(
    method: KexMethod,
    versions: (&[u8], &[u8]),
    kexinits: (&[u8], &[u8]),
    host_blob: &[u8],
    q_c: &[u8],
    q_s: &[u8],
    k: &[u8],
) -> Vec<u8> {
    let mut w = Writer::new();
    w.string(versions.0).string(versions.1).string(kexinits.0).string(kexinits.1);
    w.string(host_blob).string(q_c).string(q_s).raw(k);
    hash_of(method).of(&w.0)
}

/// The message `SSH_MSG_KEX_ECDH_REPLY`. With `sign_other`, the signature is over another value.
pub(crate) fn reply_message(host: &HostPair, q_s: &[u8], h: &[u8], sign_other: bool) -> Vec<u8> {
    let signed = if sign_other { digest::digest(&digest::SHA256, b"other").as_ref().to_vec() } else { h.to_vec() };
    let mut reply = Writer::new();
    reply.u8(MSG_KEX_ECDH_REPLY).string(&host.blob()).string(q_s).string(&host.sign(&signed));
    reply.into_bytes()
}

/// The keys of RFC 4253, 7.2: `HASH(K || H || letter || session_id)`, extended.
fn derive(method: KexMethod, k: &[u8], h: &[u8], letter: u8, session_id: &[u8], len: usize) -> Vec<u8> {
    let hash = hash_of(method);
    let mut w = Writer::new();
    w.raw(k).raw(h).u8(letter).raw(session_id);
    let mut out = hash.of(&w.0);
    while out.len() < len {
        let mut more = Writer::new();
        more.raw(k).raw(h).raw(&out);
        out.extend(hash.of(&more.0));
    }
    out.truncate(len);
    out
}

/// The `SSH_MSG_KEXINIT` of the server with the methods in the list.
pub(crate) fn kexinit(methods: &[&str]) -> Vec<u8> {
    let mut cookie = [0u8; 16];
    SystemRandom::new().fill(&mut cookie).unwrap();
    let ciphers = ["chacha20-poly1305@openssh.com", "aes256-gcm@openssh.com"];
    let mut w = Writer::new();
    w.u8(MSG_KEXINIT).raw(&cookie);
    w.name_list(methods).name_list(&["ssh-ed25519"]);
    w.name_list(&ciphers).name_list(&ciphers);
    w.name_list(&["hmac-sha2-256"]).name_list(&["hmac-sha2-256"]);
    w.name_list(&["none"]).name_list(&["none"]);
    w.name_list(&[]).name_list(&[]);
    w.bool(false).u32(0);
    w.into_bytes()
}

/// A `SSH_MSG_KEXINIT` without the name of the post-quantum method.
pub(crate) fn without_pq(kexinit: &[u8]) -> Vec<u8> {
    let mut r = Reader::new(kexinit);
    r.u8().unwrap();
    let cookie = r.take(16).unwrap();
    let kex = r.name_list().unwrap();
    let kept: Vec<&str> = kex.into_iter().filter(|n| *n != "mlkem768x25519-sha256").collect();
    let mut w = Writer::new();
    w.u8(MSG_KEXINIT).raw(cookie).name_list(&kept).raw(r.rest());
    w.into_bytes()
}

/// The names of the methods of a `SSH_MSG_KEXINIT`.
fn methods_of(kexinit: &[u8]) -> Vec<String> {
    let mut r = Reader::new(kexinit);
    r.u8().unwrap();
    r.take(16).unwrap();
    r.name_list().unwrap().into_iter().map(str::to_string).collect()
}

struct Conn {
    reader: PacketReader,
    writer: PacketWriter,
    config: ServerConfig,
    host: Arc<HostPair>,
    log: Arc<Mutex<ServerLog>>,
    client_version: Vec<u8>,
    session_id: Option<Vec<u8>>,
    /// The packets that came while a key exchange of the server ran.
    backlog: VecDeque<Vec<u8>>,
    /// The channels: the number of the client, by our number.
    channels: Vec<u32>,
}

type Res<T> = Result<T, String>;

fn io<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

async fn serve(
    stream: tokio::net::TcpStream,
    config: ServerConfig,
    host: Arc<HostPair>,
    log: Arc<Mutex<ServerLog>>,
) -> Res<()> {
    let (read_half, mut write_half) = stream.into_split();
    write_half.write_all(&[SERVER_VERSION, b"\r\n"].concat()).await.map_err(io)?;
    let mut reader = PacketReader::new(read_half);
    let client_version = reader.read_version().await.map_err(io)?;
    let mut conn = Conn {
        reader,
        writer: PacketWriter::new(write_half),
        config,
        host,
        log,
        client_version,
        session_id: None,
        backlog: VecDeque::new(),
        channels: Vec::new(),
    };
    conn.key_exchange().await?;
    loop {
        let packet = match conn.backlog.pop_front() {
            Some(p) => p,
            None => conn.reader.read_packet().await.map_err(io)?,
        };
        if !conn.on_packet(&packet).await? {
            return Ok(());
        }
    }
}

impl Conn {
    async fn send(&mut self, payload: &[u8]) -> Res<()> {
        self.writer.write_packet(payload).await.map_err(io)
    }

    /// One key exchange, started by the server: its `SSH_MSG_KEXINIT`, the read of the client list,
    /// the method, the reply, and the new keys.
    async fn key_exchange(&mut self) -> Res<()> {
        let names: Vec<&str> = self.config.methods.iter().map(|m| m.name()).collect();
        let mut with_strict = names.clone();
        with_strict.push(STRICT_SERVER);
        // The list that the server has, and the list that the client sees.
        let ours_true = kexinit(&with_strict);
        let ours_sent = if self.config.proxy_hides_pq { without_pq(&ours_true) } else { ours_true.clone() };
        self.send(&ours_sent).await?;
        let theirs_sent = loop {
            let p = self.reader.read_packet().await.map_err(io)?;
            if p[0] == MSG_KEXINIT {
                break p;
            }
            self.backlog.push_back(p);
        };
        // The proxy removes the name from the list of the client too.
        let theirs_seen = if self.config.proxy_hides_pq { without_pq(&theirs_sent) } else { theirs_sent.clone() };
        let client_methods = methods_of(&theirs_seen);
        let method = client_methods
            .iter()
            .filter(|n| *n != STRICT_CLIENT)
            .find_map(|n| KexMethod::from_name(n).filter(|m| self.config.methods.contains(m)))
            .ok_or("no common method")?;
        let init = loop {
            let p = self.reader.read_packet().await.map_err(io)?;
            if p[0] == MSG_KEX_ECDH_INIT {
                break p;
            }
            self.backlog.push_back(p);
        };
        let mut r = Reader::new(&init);
        r.u8().map_err(io)?;
        let q_c = r.string().map_err(io)?.to_vec();
        r.finish().map_err(io)?;
        let (q_s, k) = server_values(method, &q_c, None);
        let h = exchange_hash(
            method,
            (&self.client_version, SERVER_VERSION),
            (&theirs_seen, &ours_true),
            &self.host.blob(),
            &q_c,
            &q_s,
            &k,
        );
        let reply = reply_message(&self.host, &q_s, &h, false);
        self.send(&reply).await?;
        let session_id = self.session_id.get_or_insert_with(|| h.clone()).clone();
        let (cipher, c2s_len, s2c_len) = ("chacha20-poly1305@openssh.com", 64, 64);
        let key_c2s = derive(method, &k, &h, b'C', &session_id, c2s_len);
        let key_s2c = derive(method, &k, &h, b'D', &session_id, s2c_len);
        let opening = DirectionKey::new(cipher, &key_c2s, &[]).ok_or("cipher")?;
        let sealing = DirectionKey::new(cipher, &key_s2c, &[]).ok_or("cipher")?;
        self.send(&[MSG_NEWKEYS]).await?;
        self.writer.new_key(sealing);
        let newkeys = loop {
            let p = self.reader.read_packet().await.map_err(io)?;
            if p == [MSG_NEWKEYS] {
                break p;
            }
            self.backlog.push_back(p);
        };
        let _ = newkeys;
        self.reader.new_key(opening);
        self.log.lock().unwrap_or_else(PoisonError::into_inner).methods.push(method);
        Ok(())
    }

    /// Answer one packet of the client. `false` ends the connection.
    async fn on_packet(&mut self, p: &[u8]) -> Res<bool> {
        let mut r = Reader::new(p);
        match r.u8().map_err(io)? {
            1 => return Ok(false),
            // SSH_MSG_SERVICE_REQUEST
            5 => {
                let name = r.string().map_err(io)?.to_vec();
                let mut w = Writer::new();
                w.u8(6).string(&name);
                self.send(&w.0).await?;
            }
            // SSH_MSG_USERAUTH_REQUEST: the test server accepts each key.
            50 => {
                self.log.lock().unwrap_or_else(PoisonError::into_inner).auth_requests += 1;
                self.send(&[52]).await?;
                for _ in 0..self.config.rekeys {
                    self.key_exchange().await?;
                }
            }
            // SSH_MSG_CHANNEL_OPEN
            90 => {
                let kind = r.string().map_err(io)?.to_vec();
                let client_id = r.u32().map_err(io)?;
                if kind != b"session" {
                    return Err("only session channels".to_string());
                }
                self.channels.push(client_id);
                let ours = u32::try_from(self.channels.len() - 1).map_err(io)?;
                let mut w = Writer::new();
                w.u8(91).u32(client_id).u32(ours).u32(2 << 20).u32(32 * 1024);
                self.send(&w.0).await?;
            }
            // SSH_MSG_CHANNEL_REQUEST
            98 => {
                let ours = r.u32().map_err(io)?;
                let kind = r.text().map_err(io)?.to_string();
                let want_reply = r.bool().map_err(io)?;
                let client_id = *self.channels.get(usize::try_from(ours).map_err(io)?).ok_or("channel")?;
                if want_reply {
                    let mut w = Writer::new();
                    w.u8(99).u32(client_id);
                    self.send(&w.0).await?;
                }
                if kind == "exec" {
                    let command = r.text().map_err(io)?.to_string();
                    self.log.lock().unwrap_or_else(PoisonError::into_inner).commands.push(command);
                    let mut w = Writer::new();
                    w.u8(94).u32(client_id).string(b"ok\n");
                    self.send(&w.0).await?;
                    let mut w = Writer::new();
                    w.u8(98).u32(client_id).text("exit-status").bool(false).u32(0);
                    self.send(&w.0).await?;
                    let mut w = Writer::new();
                    w.u8(96).u32(client_id);
                    self.send(&w.0).await?;
                    let mut w = Writer::new();
                    w.u8(97).u32(client_id);
                    self.send(&w.0).await?;
                }
            }
            _ => {}
        }
        Ok(true)
    }
}
