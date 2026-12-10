// SPDX-License-Identifier: MIT OR Apache-2.0
//! The inputs and the messages of the signer (4.13a, 4.23, 4.24). All use the data types of SSH
//! (RFC 4251, 5).
//!
//! The standard input of the signer, written one time by the runner node, then closed. It holds
//! no private key (4.23):
//!
//! ```text
//! string  "pupitre-signer-v1"
//! string  public key           the public key of the run, in the SSH wire form
//! uint32  count of hosts
//!   uint32  index              the place of the host in ssh.json
//!   string  user               the SSH user of the host (4.13)
//!   uint32  count of keys
//!     string  public key       a pinned host key, in the SSH wire form
//! ```
//!
//! A message: `uint32` length, then the body. The first byte of the body is the type. A body has
//! 65,536 bytes at most (4.24).
//!
//! | Type | Message | Body |
//! | --- | --- | --- |
//! | 1 | `READY` | none |
//! | 2 | `SIGN` | `uint32` index, `string` host key, `string` exchange hash, `string` signature of the host, `string` data |
//! | 3 | `SIGNATURE` | `string` signature blob |
//! | 4 | `REFUSED` | `string` reason |
//! | 5 | `RELAY_SIGN` | `uint64` n, `uint32` index, `string` data |
//! | 6 | `RELAY_SIGNATURE` | `uint64` n, `string` signature |
//! | 7 | `RELAY_REFUSED` | `uint64` n, `string` page refusal code (11.9) |
//! | 8 | `STATE` | `string` `attached`, `detached` or `done` |
//! | 9 | `KEX` | `uint32` index, `string` method of the list of 4.22 |

use std::io::{Read, Write};

use pupitre_core::run::KexMethod;
use pupitre_store::types::SignRefusal;

use super::wire::{Reader, WireError, Writer};

/// The name at the start of the standard input.
pub const INPUT_MAGIC: &[u8] = b"pupitre-signer-v1";

/// The most hosts of one run (4.4, 6.12): the same constant as the broker reads in `ssh.json`.
pub use crate::settings::MAX_HOSTS;

/// The largest public key of a host in the SSH wire form (RFC 4253, 6.6): an RSA key of 8192 bits. It holds the string
/// `ssh-rsa`, the exponent of 3 bytes (65537), and the modulus of 1024 bytes with one byte for the sign. Each string has
/// 4 bytes of length. The other types are smaller (4.22).
pub const MAX_KEY_BLOB: usize = (4 + 7) + (4 + 3) + (4 + 1024 + 1);

/// The bytes of all the user names of the input: the run record has 1 MiB at most (4.35), and it holds each user.
const MAX_USER_BYTES: usize = 1 << 20;

/// The largest standard input (4.23). It holds the run key, then for each of `MAX_HOSTS` hosts the index, the length
/// of its user, the count of keys and `MAX_KEYS_PER_HOST` keys of `MAX_KEY_BLOB` bytes, and the users in all. The input
/// of 1,000 hosts with 64 keys each is far above 4 MiB, so the bound comes from the constants.
pub const MAX_INPUT: usize = (4 + INPUT_MAGIC.len())
    + (4 + MAX_KEY_BLOB)
    + 4
    + MAX_HOSTS * (4 + 4 + 4 + MAX_KEYS_PER_HOST * (4 + MAX_KEY_BLOB))
    + MAX_USER_BYTES;

/// The largest message of the socket pair.
pub const MAX_MESSAGE: usize = 64 * 1024;

/// The most pinned keys of one host. A file of pinned keys gives a few lines for each name.
pub const MAX_KEYS_PER_HOST: usize = 64;

/// `READY`
pub const READY: u8 = 1;
/// `SIGN`
pub const SIGN: u8 = 2;
/// `SIGNATURE`
pub const SIGNATURE: u8 = 3;
/// `REFUSED`
pub const REFUSED: u8 = 4;
/// `RELAY_SIGN`
pub const RELAY_SIGN: u8 = 5;
/// `RELAY_SIGNATURE`
pub const RELAY_SIGNATURE: u8 = 6;
/// `RELAY_REFUSED`
pub const RELAY_REFUSED: u8 = 7;
/// `STATE`
pub const STATE: u8 = 8;
/// `KEX`
pub const KEX: u8 = 9;

/// The pinned keys of one host of the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedHost {
    /// The index of the host in `ssh.json`.
    pub index: u32,
    /// The SSH user of the host (4.13).
    pub user: String,
    /// The public keys, in the SSH wire form.
    pub keys: Vec<Vec<u8>>,
}

/// The standard input of the signer (4.23): the public key of the run, and the user and the
/// pinned keys of each host. It holds no private key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignerInput {
    /// The public key of the run, in the SSH wire form.
    pub run_key: Vec<u8>,
    /// The user and the pinned keys of each host of the run.
    pub hosts: Vec<PinnedHost>,
}

/// The bytes of the standard input.
pub fn encode_input(input: &SignerInput) -> Vec<u8> {
    let mut w = Writer::new();
    w.string(INPUT_MAGIC).string(&input.run_key);
    w.u32(u32::try_from(input.hosts.len()).unwrap_or(u32::MAX));
    for host in &input.hosts {
        w.u32(host.index).text(&host.user).u32(u32::try_from(host.keys.len()).unwrap_or(u32::MAX));
        for key in &host.keys {
            w.string(key);
        }
    }
    w.into_bytes()
}

/// Read the standard input with the strict rules of 2.10: a wrong magic text, a count above the
/// bound or a byte after the last item gives an error.
pub fn decode_input(bytes: &[u8]) -> Result<SignerInput, WireError> {
    let mut r = Reader::new(bytes);
    if r.string()? != INPUT_MAGIC {
        return Err(WireError);
    }
    let run_key = r.string()?.to_vec();
    let count = r.u32()?;
    if usize::try_from(count).map_err(|_| WireError)? > MAX_HOSTS {
        return Err(WireError);
    }
    let mut hosts = Vec::new();
    for _ in 0..count {
        let index = r.u32()?;
        let user = r.text()?.to_string();
        let n = usize::try_from(r.u32()?).map_err(|_| WireError)?;
        if n > MAX_KEYS_PER_HOST {
            return Err(WireError);
        }
        let mut keys = Vec::with_capacity(n);
        for _ in 0..n {
            keys.push(r.string()?.to_vec());
        }
        hosts.push(PinnedHost { index, user, keys });
    }
    r.finish()?;
    Ok(SignerInput { run_key, hosts })
}

/// A request of the broker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignRequest {
    /// The index of the host of the connection.
    pub index: u32,
    /// The host key that the host sent.
    pub host_key: Vec<u8>,
    /// The exchange hash H of the connection (RFC 4253, 8).
    pub exchange_hash: Vec<u8>,
    /// The signature of the host over H.
    pub host_signature: Vec<u8>,
    /// The data to sign (RFC 4252, 7).
    pub data: Vec<u8>,
}

impl SignRequest {
    /// The body of the message `SIGN`.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(SIGN)
            .u32(self.index)
            .string(&self.host_key)
            .string(&self.exchange_hash)
            .string(&self.host_signature)
            .string(&self.data);
        w.into_bytes()
    }

    /// Read the body of a message `SIGN`.
    pub fn decode(body: &[u8]) -> Result<SignRequest, WireError> {
        let mut r = Reader::new(body);
        if r.u8()? != SIGN {
            return Err(WireError);
        }
        let request = SignRequest {
            index: r.u32()?,
            host_key: r.string()?.to_vec(),
            exchange_hash: r.string()?.to_vec(),
            host_signature: r.string()?.to_vec(),
            data: r.string()?.to_vec(),
        };
        r.finish()?;
        Ok(request)
    }
}

/// The answer of the signer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignAnswer {
    /// The signature blob.
    Signature(Vec<u8>),
    /// A refusal, with its reason.
    Refused(String),
}

impl SignAnswer {
    /// The body of the message.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        match self {
            SignAnswer::Signature(s) => w.u8(SIGNATURE).string(s),
            SignAnswer::Refused(r) => w.u8(REFUSED).text(r),
        };
        w.into_bytes()
    }

    /// Read the body of a message `SIGNATURE` or `REFUSED`.
    pub fn decode(body: &[u8]) -> Result<SignAnswer, WireError> {
        let mut r = Reader::new(body);
        let answer = match r.u8()? {
            SIGNATURE => SignAnswer::Signature(r.string()?.to_vec()),
            REFUSED => SignAnswer::Refused(r.text()?.to_string()),
            _ => return Err(WireError),
        };
        r.finish()?;
        Ok(answer)
    }
}

/// A message of the second socket pair, between the signer and the runner node, or a message that
/// the runner node writes to the broker (4.24).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayMessage {
    /// `RELAY_SIGN`: the signer asks the page for a signature.
    Sign {
        /// The counter of the run (4.24).
        n: u64,
        /// The index of the host.
        index: u32,
        /// The data to sign.
        data: Vec<u8>,
    },
    /// `RELAY_SIGNATURE`: the page returns the signature.
    Signature {
        /// The counter of the request.
        n: u64,
        /// The signature blob.
        sig: Vec<u8>,
    },
    /// `RELAY_REFUSED`: the page refuses.
    Refused {
        /// The counter of the request.
        n: u64,
        /// The refusal code of 11.9.
        reason: SignRefusal,
    },
    /// `STATE`: the state of the relay.
    State(RelayState),
    /// `KEX`: the method of one key exchange of the host of that index (4.22).
    Kex {
        /// The index of the host.
        index: u32,
        /// The method.
        method: KexMethod,
    },
}

/// The state of the relay (4.24).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayState {
    /// The last poll of the page is less than 40 s old.
    Attached,
    /// Else.
    Detached,
    /// The run ended.
    Done,
}

impl RelayState {
    /// The name of the state, as `STATE` carries it.
    pub fn name(self) -> &'static str {
        match self {
            RelayState::Attached => "attached",
            RelayState::Detached => "detached",
            RelayState::Done => "done",
        }
    }

    /// The state of a name, or `None`.
    pub fn from_name(name: &str) -> Option<RelayState> {
        [RelayState::Attached, RelayState::Detached, RelayState::Done].into_iter().find(|s| s.name() == name)
    }
}

impl RelayMessage {
    /// The body of the message.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        match self {
            RelayMessage::Sign { n, index, data } => w.u8(RELAY_SIGN).u64(*n).u32(*index).string(data),
            RelayMessage::Signature { n, sig } => w.u8(RELAY_SIGNATURE).u64(*n).string(sig),
            RelayMessage::Refused { n, reason } => w.u8(RELAY_REFUSED).u64(*n).text(reason.name()),
            RelayMessage::State(state) => w.u8(STATE).text(state.name()),
            RelayMessage::Kex { index, method } => w.u8(KEX).u32(*index).text(method.name()),
        };
        w.into_bytes()
    }

    /// Read the body of a message of types 5 to 9 with the strict rules of 2.10. An unknown type,
    /// a refusal code or a state or a method that is not on its list, a short body or a byte
    /// after the last member gives an error.
    pub fn decode(body: &[u8]) -> Result<RelayMessage, WireError> {
        if body.len() > MAX_MESSAGE {
            return Err(WireError);
        }
        let mut r = Reader::new(body);
        let message = match r.u8()? {
            RELAY_SIGN => RelayMessage::Sign { n: r.u64()?, index: r.u32()?, data: r.string()?.to_vec() },
            RELAY_SIGNATURE => RelayMessage::Signature { n: r.u64()?, sig: r.string()?.to_vec() },
            RELAY_REFUSED => {
                RelayMessage::Refused { n: r.u64()?, reason: SignRefusal::from_name(r.text()?).ok_or(WireError)? }
            }
            STATE => RelayMessage::State(RelayState::from_name(r.text()?).ok_or(WireError)?),
            KEX => RelayMessage::Kex { index: r.u32()?, method: KexMethod::from_name(r.text()?).ok_or(WireError)? },
            _ => return Err(WireError),
        };
        r.finish()?;
        Ok(message)
    }
}

/// `READY`: the body is the type and nothing else.
pub fn encode_ready() -> Vec<u8> {
    vec![READY]
}

/// Read the body of a message `READY`.
pub fn decode_ready(body: &[u8]) -> Result<(), WireError> {
    if body == [READY] { Ok(()) } else { Err(WireError) }
}

/// Write one message: the length, then the body.
pub fn write_message(out: &mut impl Write, body: &[u8]) -> std::io::Result<()> {
    if body.len() > MAX_MESSAGE {
        return Err(std::io::Error::other("the message is above the bound"));
    }
    let mut bytes = u32::try_from(body.len()).unwrap_or(u32::MAX).to_be_bytes().to_vec();
    bytes.extend_from_slice(body);
    out.write_all(&bytes)?;
    out.flush()
}

/// Read one message. `None` at the end of the stream before a message.
pub fn read_message(input: &mut impl Read) -> std::io::Result<Option<Vec<u8>>> {
    let mut len = [0u8; 4];
    match input.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = usize::try_from(u32::from_be_bytes(len)).unwrap_or(usize::MAX);
    if len == 0 || len > MAX_MESSAGE {
        return Err(std::io::Error::other("a message of the socket pair is empty or above the bound"));
    }
    let mut body = vec![0u8; len];
    input.read_exact(&mut body)?;
    Ok(Some(body))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> SignerInput {
        SignerInput {
            run_key: b"RUNKEY".to_vec(),
            hosts: vec![
                PinnedHost { index: 0, user: "deploy".into(), keys: vec![b"k1".to_vec()] },
                PinnedHost { index: 3, user: "root".into(), keys: vec![] },
            ],
        }
    }

    #[test]
    fn p4_23_the_input_reads_back_and_holds_no_private_key() {
        let bytes = encode_input(&input());
        assert_eq!(decode_input(&bytes).unwrap(), input());
        // A byte after the last item, a cut, another magic text and a count above the bound.
        let mut long = bytes.clone();
        long.push(0);
        assert!(decode_input(&long).is_err());
        assert!(decode_input(&bytes[..bytes.len() - 1]).is_err());
        assert!(decode_input(&bytes[1..]).is_err());
        let mut many = Writer::new();
        many.string(INPUT_MAGIC).string(b"K").u32(u32::try_from(MAX_HOSTS + 1).unwrap());
        assert!(decode_input(&many.into_bytes()).is_err());
    }

    /// The public key of a host in the SSH wire form: a list of strings.
    fn key_blob(parts: &[&[u8]]) -> Vec<u8> {
        let mut w = Writer::new();
        for part in parts {
            w.string(part);
        }
        w.into_bytes()
    }

    /// The three keys of the test of 1,000 hosts: Ed25519, ECDSA P-521 and RSA 4096. The input holds the keys as bytes,
    /// so the test needs no real key.
    fn three_keys() -> Vec<Vec<u8>> {
        let rsa_modulus = [&[0u8][..], &[0xc5; 512]].concat();
        vec![
            key_blob(&[b"ssh-ed25519", &[7; 32]]),
            key_blob(&[b"ecdsa-sha2-nistp521", b"nistp521", &[4; 133]]),
            key_blob(&[b"ssh-rsa", &[1, 0, 1], &rsa_modulus]),
        ]
    }

    fn many_hosts(count: u32) -> SignerInput {
        let keys = three_keys();
        let run_key = keys[0].clone();
        let hosts =
            (0..count).map(|index| PinnedHost { index, user: "deploy".to_string(), keys: keys.clone() }).collect();
        SignerInput { run_key, hosts }
    }

    /// 4.4, 6.12: the signer reads the same count of hosts as `runner.max_hosts` allows and the broker reads: 1,000 (the
    /// range of the key is 1 to 1,000). The input of 1,000 hosts with three keys each fits `MAX_INPUT`. 1,001 hosts give
    /// an error. Before the change, the constant was 10,000.
    #[test]
    fn p4_23_the_input_holds_1000_hosts_with_three_keys_each_and_refuses_1001() {
        assert_eq!(MAX_HOSTS, 1_000);
        assert_eq!(MAX_HOSTS, crate::broker::config::MAX_HOSTS, "the broker and the signer use one constant");
        let input = many_hosts(1_000);
        let bytes = encode_input(&input);
        assert!(bytes.len() <= MAX_INPUT, "MAX_INPUT holds the input: {} of {MAX_INPUT}", bytes.len());
        assert_eq!(decode_input(&bytes).unwrap(), input);
        assert!(decode_input(&encode_input(&many_hosts(1_001))).is_err());
    }

    /// 4.23: `MAX_INPUT` holds the largest input that the other bounds allow: 1,000 hosts with 64 keys of the largest
    /// size, and the users of a record of 1 MiB.
    #[test]
    fn p4_23_the_bound_of_the_input_comes_from_the_other_bounds() {
        let key = vec![0u8; MAX_KEY_BLOB];
        let host = PinnedHost { index: u32::MAX, user: String::new(), keys: vec![key; MAX_KEYS_PER_HOST] };
        let one = encode_input(&SignerInput { run_key: vec![0; MAX_KEY_BLOB], hosts: vec![host.clone()] }).len();
        let head = encode_input(&SignerInput { run_key: vec![0; MAX_KEY_BLOB], hosts: vec![] }).len();
        assert!(head + MAX_HOSTS * (one - head) + (1 << 20) <= MAX_INPUT);
        assert_eq!(MAX_KEY_BLOB, 1047, "an RSA key of 8192 bits in the SSH wire form");
    }

    #[test]
    fn p4_24_the_broker_messages_read_back() {
        let request = SignRequest {
            index: 2,
            host_key: vec![1],
            exchange_hash: vec![2; 32],
            host_signature: vec![3],
            data: vec![4],
        };
        assert_eq!(SignRequest::decode(&request.encode()).unwrap(), request);
        for answer in [SignAnswer::Signature(vec![9; 5]), SignAnswer::Refused("replay".into())] {
            assert_eq!(SignAnswer::decode(&answer.encode()).unwrap(), answer);
        }
        assert_eq!(decode_ready(&encode_ready()), Ok(()));
        assert!(decode_ready(&[READY, 0]).is_err());
        assert!(decode_ready(&[SIGN]).is_err());
        let mut buf = Vec::new();
        write_message(&mut buf, &request.encode()).unwrap();
        let mut cursor = std::io::Cursor::new(buf);
        assert_eq!(read_message(&mut cursor).unwrap().unwrap(), request.encode());
        assert_eq!(read_message(&mut cursor).unwrap(), None);
    }

    fn relay_messages() -> Vec<RelayMessage> {
        let mut all = vec![
            RelayMessage::Sign { n: 1 << 40, index: 7, data: vec![5; 300] },
            RelayMessage::Signature { n: 2, sig: vec![6; 64] },
            RelayMessage::State(RelayState::Attached),
            RelayMessage::State(RelayState::Detached),
            RelayMessage::State(RelayState::Done),
        ];
        for reason in [
            SignRefusal::NotUserauth,
            SignRefusal::WrongUser,
            SignRefusal::WrongKey,
            SignRefusal::UnknownRun,
            SignRefusal::HostNotApproved,
            SignRefusal::Replay,
            SignRefusal::CapReached,
        ] {
            all.push(RelayMessage::Refused { n: 3, reason });
        }
        for method in KexMethod::ALL {
            all.push(RelayMessage::Kex { index: 1, method: *method });
        }
        all
    }

    #[test]
    fn p4_24_each_relay_message_reads_back() {
        for message in relay_messages() {
            assert_eq!(RelayMessage::decode(&message.encode()).unwrap(), message);
        }
    }

    #[test]
    fn p4_24_a_short_frame_and_a_long_frame_are_refused() {
        for message in relay_messages() {
            let body = message.encode();
            // Each cut gives an error, and each added byte gives an error.
            for cut in 0..body.len() {
                assert!(RelayMessage::decode(&body[..cut]).is_err(), "{message:?} cut at {cut}");
            }
            let mut long = body.clone();
            long.push(0);
            assert!(RelayMessage::decode(&long).is_err(), "{message:?} with a byte more");
        }
        // The frame of the socket: the bound is 65,536 bytes.
        let mut out = Vec::new();
        assert!(write_message(&mut out, &vec![0; MAX_MESSAGE + 1]).is_err());
        assert!(write_message(&mut out, &vec![0; MAX_MESSAGE]).is_ok());
        let mut big = ((MAX_MESSAGE + 1) as u32).to_be_bytes().to_vec();
        big.extend(vec![0; 8]);
        assert!(read_message(&mut std::io::Cursor::new(big)).is_err());
        let zero = 0u32.to_be_bytes().to_vec();
        assert!(read_message(&mut std::io::Cursor::new(zero)).is_err());
        let body = RelayMessage::Sign { n: 1, index: 0, data: vec![0; MAX_MESSAGE] }.encode();
        assert!(RelayMessage::decode(&body).is_err());
    }

    #[test]
    fn p4_24_an_unknown_type_is_refused() {
        for t in [0u8, 1, 2, 3, 4, 10, 255] {
            assert!(RelayMessage::decode(&[t]).is_err(), "type {t}");
        }
        assert!(RelayMessage::decode(&[]).is_err());
    }

    #[test]
    fn p4_24_kex_refuses_a_method_that_is_not_on_the_list_of_4_22() {
        let mut w = Writer::new();
        w.u8(KEX).u32(0).text("diffie-hellman-group14-sha256");
        assert!(RelayMessage::decode(&w.into_bytes()).is_err());
        let mut w = Writer::new();
        w.u8(KEX).u32(0).text("");
        assert!(RelayMessage::decode(&w.into_bytes()).is_err());
        for name in [
            "mlkem768x25519-sha256",
            "curve25519-sha256",
            "curve25519-sha256@libssh.org",
            "ecdh-sha2-nistp256",
            "ecdh-sha2-nistp384",
        ] {
            let mut w = Writer::new();
            w.u8(KEX).u32(4).text(name);
            assert!(matches!(RelayMessage::decode(&w.into_bytes()), Ok(RelayMessage::Kex { index: 4, .. })));
        }
    }

    #[test]
    fn p4_24_state_and_refusal_refuse_a_name_that_is_not_on_the_list() {
        let mut w = Writer::new();
        w.u8(STATE).text("lost");
        assert!(RelayMessage::decode(&w.into_bytes()).is_err());
        let mut w = Writer::new();
        w.u8(RELAY_REFUSED).u64(1).text("because");
        assert!(RelayMessage::decode(&w.into_bytes()).is_err());
    }
}
