// SPDX-License-Identifier: MIT OR Apache-2.0
//! The loop of the signer on two socket pairs (4.22, 4.23, 4.24): the start frame, the messages in
//! both directions, the wait bound, and the end of each pair. The test plays the broker and the
//! runner node.

use std::time::Duration;

use super::*;
use crate::signer::keys::tests::HostPair;
use crate::signer::protocol::{PinnedHost, SignAnswer, read_message};
use pupitre_store::types::SignRefusal;

const USER: &str = "deploy";

struct Lab {
    host: HostPair,
    run: HostPair,
    /// The end of the broker.
    broker: UnixStream,
    /// The end of the runner node.
    runner: UnixStream,
    done: std::thread::JoinHandle<Result<(), String>>,
}

fn start_of(host: &HostPair, run: &HostPair, wait: Duration) -> Start {
    Start {
        limits: Limits { max_per_host: 4, max_open: 2 },
        wait,
        input: SignerInput {
            run_key: run.blob(),
            hosts: vec![PinnedHost { index: 0, user: USER.to_string(), keys: vec![host.blob()] }],
        },
    }
}

fn lab_with(wait: Duration) -> Lab {
    let (host, run) = (HostPair::new(), HostPair::new());
    let (broker, signer_broker) = UnixStream::pair().unwrap();
    let (runner, signer_runner) = UnixStream::pair().unwrap();
    let start = start_of(&host, &run, wait);
    let done = std::thread::spawn(move || serve(start, signer_runner, signer_broker));
    let mut lab = Lab { host, run, broker, runner, done };
    for s in [&mut lab.broker, &mut lab.runner] {
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    }
    assert_eq!(read_message(&mut lab.broker).unwrap().unwrap(), encode_ready());
    lab
}

fn lab() -> Lab {
    lab_with(Duration::from_secs(30))
}

impl Lab {
    fn sign_request(&self, hash: u8) -> SignRequest {
        let h = vec![hash; 32];
        let mut w = Writer::new();
        w.string(&h).u8(50).text(USER).text("ssh-connection").text("publickey").bool(true);
        w.text("ssh-ed25519").string(&self.run.blob());
        SignRequest {
            index: 0,
            host_key: self.host.blob(),
            exchange_hash: h.clone(),
            host_signature: self.host.sign(&h),
            data: w.into_bytes(),
        }
    }

    fn send(&mut self, request: &SignRequest) {
        write_message(&mut self.broker, &request.encode()).unwrap();
    }

    fn answer(&mut self) -> SignAnswer {
        SignAnswer::decode(&read_message(&mut self.broker).unwrap().unwrap()).unwrap()
    }

    fn relay_message(&mut self) -> RelayMessage {
        RelayMessage::decode(&read_message(&mut self.runner).unwrap().unwrap()).unwrap()
    }

    fn reply(&mut self, message: &RelayMessage) {
        write_message(&mut self.runner, &message.encode()).unwrap();
    }
}

/// 4.23: the start frame of 1,000 hosts (`runner.max_hosts` at most) with an Ed25519, an ECDSA P-521 and an RSA 4096
/// key for each host, and `read_start` reads it. A frame of 1,001 hosts is refused.
#[test]
fn p4_23_the_start_frame_of_1000_hosts_reads_back() {
    let blob = |parts: &[&[u8]]| {
        let mut w = Writer::new();
        for part in parts {
            w.string(part);
        }
        w.into_bytes()
    };
    let modulus = [&[0u8][..], &[0xc5; 512]].concat();
    let keys = vec![
        blob(&[b"ssh-ed25519", &[7; 32]]),
        blob(&[b"ecdsa-sha2-nistp521", b"nistp521", &[4; 133]]),
        blob(&[b"ssh-rsa", &[1, 0, 1], &modulus]),
    ];
    let start = |count: u32| Start {
        limits: Limits { max_per_host: 4, max_open: 2 },
        wait: Duration::from_secs(30),
        input: SignerInput {
            run_key: keys[0].clone(),
            hosts: (0..count).map(|index| PinnedHost { index, user: USER.to_string(), keys: keys.clone() }).collect(),
        },
    };
    let bytes = encode_start(&start(1_000));
    assert_eq!(read_start(&mut std::io::Cursor::new(bytes)).unwrap(), start(1_000));
    assert!(read_start(&mut std::io::Cursor::new(encode_start(&start(1_001)))).is_err());
    // A frame that claims more bytes than it holds is refused, with no buffer for the claim.
    let mut cut = encode_start(&start(3));
    cut.truncate(cut.len() - 5);
    assert!(read_start(&mut std::io::Cursor::new(cut)).is_err());
}

#[test]
fn p4_22_the_start_frame_reads_back_and_a_wrong_frame_is_refused() {
    let (host, run) = (HostPair::new(), HostPair::new());
    let start = start_of(&host, &run, Duration::from_millis(60_000));
    let bytes = encode_start(&start);
    assert_eq!(read_start(&mut std::io::Cursor::new(bytes.clone())).unwrap(), start);
    // A cut at each place, and a byte after the input.
    for cut in 0..bytes.len() {
        assert!(read_start(&mut std::io::Cursor::new(bytes[..cut].to_vec())).is_err(), "cut at {cut}");
    }
    let mut long = bytes.clone();
    long.push(0);
    let body_len = u32::try_from(long.len() - 4).unwrap().to_be_bytes();
    long[..4].copy_from_slice(&body_len);
    assert!(read_start(&mut std::io::Cursor::new(long)).is_err(), "a byte after the input");
    // A length above the bound, a zero bound and a zero wait.
    let mut big = ((MAX_INPUT + 13) as u32).to_be_bytes().to_vec();
    big.extend([0u8; 8]);
    assert!(read_start(&mut std::io::Cursor::new(big)).is_err());
    for broken in [
        Start { limits: Limits { max_per_host: 0, max_open: 1 }, ..start.clone() },
        Start { limits: Limits { max_per_host: 1, max_open: 0 }, ..start.clone() },
        Start { wait: Duration::ZERO, ..start.clone() },
        Start { wait: Duration::from_secs(25 * 3600), ..start.clone() },
    ] {
        assert!(read_start(&mut std::io::Cursor::new(encode_start(&broken))).is_err());
    }
}

#[test]
fn p4_24_a_request_goes_to_the_runner_node_and_the_signature_comes_back_to_the_broker() {
    let mut lab = lab();
    let request = lab.sign_request(1);
    lab.send(&request);
    let RelayMessage::Sign { n, index, data } = lab.relay_message() else { panic!("expected RELAY_SIGN") };
    assert_eq!((n, index), (1, 0));
    assert_eq!(data, request.data);
    let sig = lab.run.sign(&data);
    lab.reply(&RelayMessage::Signature { n, sig: sig.clone() });
    assert_eq!(lab.answer(), SignAnswer::Signature(sig));
    // The second request gets the number 2.
    lab.send(&lab.sign_request(2));
    assert!(matches!(lab.relay_message(), RelayMessage::Sign { n: 2, .. }));
    // The broker closes its socket: the signer ends with no error.
    drop(lab.broker);
    assert_eq!(lab.done.join().unwrap(), Ok(()));
}

#[test]
fn p4_23_a_request_that_fails_a_check_never_reaches_the_runner_node() {
    let mut lab = lab();
    let mut request = lab.sign_request(1);
    request.host_signature = lab.host.sign(b"other");
    lab.send(&request);
    assert_eq!(lab.answer(), SignAnswer::Refused("host_key".to_string()));
    let ok = lab.sign_request(2);
    lab.send(&ok);
    // The first message that the runner node reads is the second request, with the number 1.
    assert!(matches!(lab.relay_message(), RelayMessage::Sign { n: 1, .. }));
}

#[test]
fn p4_24_a_page_signature_that_is_not_valid_gives_a_refusal_and_never_the_signature() {
    let mut lab = lab();
    lab.send(&lab.sign_request(1));
    let RelayMessage::Sign { n, data, .. } = lab.relay_message() else { panic!() };
    lab.reply(&RelayMessage::Signature { n, sig: HostPair::new().sign(&data) });
    assert_eq!(lab.answer(), SignAnswer::Refused("auth".to_string()));
}

#[test]
fn p4_24_a_refusal_of_the_page_and_a_reply_nobody_waits_for() {
    let mut lab = lab();
    // A reply before any request is ignored.
    lab.reply(&RelayMessage::Signature { n: 5, sig: vec![1] });
    lab.send(&lab.sign_request(1));
    let RelayMessage::Sign { n, .. } = lab.relay_message() else { panic!() };
    lab.reply(&RelayMessage::Refused { n: n + 7, reason: SignRefusal::Replay });
    lab.reply(&RelayMessage::Refused { n, reason: SignRefusal::CapReached });
    assert_eq!(lab.answer(), SignAnswer::Refused("auth".to_string()));
}

/// 4.23: `limits.max_signatures_per_host` is the cap of one host in one run. With the cap 2, the third `SIGN` for one
/// host gets `limit`, and the first two get their signatures. The cap comes from the start frame, not from a default.
#[test]
fn p4_23_the_cap_of_signatures_for_one_host_comes_from_the_start_frame() {
    let (host, run) = (HostPair::new(), HostPair::new());
    let (broker, signer_broker) = UnixStream::pair().unwrap();
    let (runner, signer_runner) = UnixStream::pair().unwrap();
    let mut start = start_of(&host, &run, Duration::from_secs(30));
    start.limits = Limits { max_per_host: 2, max_open: 8 };
    let done = std::thread::spawn(move || serve(start, signer_runner, signer_broker));
    let mut lab = Lab { host, run, broker, runner, done };
    for s in [&mut lab.broker, &mut lab.runner] {
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    }
    assert_eq!(read_message(&mut lab.broker).unwrap().unwrap(), encode_ready());
    for hash in 1..=2u8 {
        let request = lab.sign_request(hash);
        lab.send(&request);
        let RelayMessage::Sign { n, data, .. } = lab.relay_message() else { panic!("expected RELAY_SIGN") };
        let sig = lab.run.sign(&data);
        lab.reply(&RelayMessage::Signature { n, sig: sig.clone() });
        assert_eq!(lab.answer(), SignAnswer::Signature(sig), "request {hash}");
    }
    lab.send(&lab.sign_request(3));
    assert_eq!(lab.answer(), SignAnswer::Refused("limit".to_string()), "the third request gets limit");
}

#[test]
fn p4_24_a_request_that_gets_no_reply_in_the_wait_bound_is_refused() {
    let mut lab = lab_with(Duration::from_millis(150));
    lab.send(&lab.sign_request(1));
    let started = Instant::now();
    assert!(matches!(lab.relay_message(), RelayMessage::Sign { n: 1, .. }));
    assert_eq!(lab.answer(), SignAnswer::Refused("auth".to_string()));
    assert!(started.elapsed() >= Duration::from_millis(100), "the refusal came before the bound");
    // A late reply has no effect, and the next request works.
    lab.reply(&RelayMessage::Signature { n: 1, sig: vec![1] });
    lab.send(&lab.sign_request(2));
    assert!(matches!(lab.relay_message(), RelayMessage::Sign { n: 2, .. }));
}

#[test]
fn p4_24_the_open_requests_are_bounded_and_the_answers_keep_the_order() {
    let mut lab = lab();
    for i in 1..=3u8 {
        lab.send(&lab.sign_request(i));
    }
    // The bound is 2: the third request is refused, but its answer waits behind the first two.
    assert!(matches!(lab.relay_message(), RelayMessage::Sign { n: 1, .. }));
    assert!(matches!(lab.relay_message(), RelayMessage::Sign { n: 2, .. }));
    let sig = |lab: &Lab, i: u8| lab.run.sign(&lab.sign_request(i).data);
    let (s1, s2) = (sig(&lab, 1), sig(&lab, 2));
    lab.reply(&RelayMessage::Signature { n: 2, sig: s2.clone() });
    lab.reply(&RelayMessage::Signature { n: 1, sig: s1.clone() });
    assert_eq!(lab.answer(), SignAnswer::Signature(s1));
    assert_eq!(lab.answer(), SignAnswer::Signature(s2));
    assert_eq!(lab.answer(), SignAnswer::Refused("limit".to_string()));
}

#[test]
fn p4_24_when_the_runner_node_closes_its_socket_each_request_is_refused() {
    let mut lab = lab();
    lab.send(&lab.sign_request(1));
    assert!(matches!(lab.relay_message(), RelayMessage::Sign { n: 1, .. }));
    // The relay is lost: the waiting request ends with a refusal, and the next ones too.
    let Lab { broker, runner, host, run, done } = lab;
    drop(runner);
    let mut lab = Lab { broker, runner: UnixStream::pair().unwrap().0, host, run, done };
    assert_eq!(lab.answer(), SignAnswer::Refused("auth".to_string()));
    lab.send(&lab.sign_request(2));
    assert_eq!(lab.answer(), SignAnswer::Refused("auth".to_string()));
    drop(lab.broker);
    assert_eq!(lab.done.join().unwrap(), Ok(()));
}

#[test]
fn p4_24_the_state_done_refuses_each_new_request() {
    let mut lab = lab();
    lab.reply(&RelayMessage::State(RelayState::Detached));
    lab.send(&lab.sign_request(1));
    assert!(matches!(lab.relay_message(), RelayMessage::Sign { n: 1, .. }));
    lab.reply(&RelayMessage::State(RelayState::Done));
    assert_eq!(lab.answer(), SignAnswer::Refused("auth".to_string()));
    lab.send(&lab.sign_request(2));
    assert_eq!(lab.answer(), SignAnswer::Refused("auth".to_string()));
}

#[test]
fn p4_24_a_message_of_another_form_from_the_runner_node_ends_the_signer_with_an_error() {
    let lab = lab();
    let Lab { mut runner, done, .. } = lab;
    // `KEX` goes from the broker to the runner node: it has no meaning for the signer.
    write_message(
        &mut runner,
        &RelayMessage::Kex { index: 0, method: pupitre_core::run::KexMethod::Curve25519Sha256 }.encode(),
    )
    .unwrap();
    assert!(done.join().unwrap().is_err());
}

#[test]
fn p4_23_a_message_of_the_broker_that_is_not_sign_ends_the_signer_with_an_error() {
    let mut lab = lab();
    write_message(&mut lab.broker, &encode_ready()).unwrap();
    assert!(lab.done.join().unwrap().is_err());
}

/// 4.24: a broker that sends more refused requests than the queue holds ends the signer with an error. Each
/// new connection of the run then fails.
#[test]
fn p4_24_a_broker_that_floods_the_refusal_queue_ends_the_signer() {
    let mut lab = lab();
    // Two open requests (max_open is 2) hold the line, then 8 refusals fit (4 x 2) and the next one ends the signer.
    for hash in 1..=2 {
        let request = lab.sign_request(hash);
        lab.send(&request);
        assert!(matches!(lab.relay_message(), RelayMessage::Sign { .. }));
    }
    for hash in 10..=18 {
        let request = lab.sign_request(hash);
        lab.send(&request);
    }
    let ended = lab.done.join().unwrap();
    assert!(ended.is_err(), "{ended:?}");
}
