// SPDX-License-Identifier: MIT OR Apache-2.0
//! The checks of the signer (4.23): each check refuses its case, the counter, the bounds, the
//! order of the answers and the replies that nobody waits for (4.24). The tests make their keys
//! with `ring`: no key is in a file of the repository.

use super::*;
use crate::signer::keys::tests::HostPair;
use crate::signer::protocol::RelayState;
use crate::signer::wire::Writer;

const USER: &str = "deploy";

struct Fixture {
    host: HostPair,
    other_host: HostPair,
    run: HostPair,
    engine: Engine,
}

fn input(host: &HostPair, other_host: &HostPair, run: &HostPair) -> SignerInput {
    SignerInput {
        run_key: run.blob(),
        hosts: vec![
            PinnedHost { index: 0, user: USER.to_string(), keys: vec![host.blob()] },
            PinnedHost { index: 1, user: "admin".to_string(), keys: vec![other_host.blob(), host.blob()] },
        ],
    }
}

fn fixture_with(limits: Limits) -> Fixture {
    let (host, other_host, run) = (HostPair::new(), HostPair::new(), HostPair::new());
    let engine = Engine::new(&input(&host, &other_host, &run), limits).unwrap();
    Fixture { host, other_host, run, engine }
}

fn fixture() -> Fixture {
    fixture_with(Limits { max_per_host: 16, max_open: 8 })
}

/// The data of 11.9 with each field that a test can change.
struct Data<'a> {
    hash: &'a [u8],
    message: u8,
    user: &'a str,
    service: &'a str,
    method: &'a str,
    boolean: bool,
    algorithm: &'a str,
    key: &'a [u8],
    tail: &'a [u8],
}

impl<'a> Data<'a> {
    fn of(hash: &'a [u8], key: &'a [u8]) -> Data<'a> {
        Data {
            hash,
            message: 50,
            user: USER,
            service: "ssh-connection",
            method: "publickey",
            boolean: true,
            algorithm: "ssh-ed25519",
            key,
            tail: b"",
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.string(self.hash)
            .u8(self.message)
            .text(self.user)
            .text(self.service)
            .text(self.method)
            .bool(self.boolean)
            .text(self.algorithm)
            .string(self.key)
            .raw(self.tail);
        w.into_bytes()
    }
}

impl Fixture {
    fn request(&self, index: u32, hash: &[u8], data: Vec<u8>) -> SignRequest {
        SignRequest {
            index,
            host_key: self.host.blob(),
            exchange_hash: hash.to_vec(),
            host_signature: self.host.sign(hash),
            data,
        }
    }

    fn good(&self, hash: &[u8]) -> SignRequest {
        self.request(0, hash, Data::of(hash, &self.run.blob()).bytes())
    }
}

fn hash(i: u8) -> Vec<u8> {
    vec![i; 32]
}

fn asked(verdict: &Verdict) -> u64 {
    match verdict {
        Verdict::Ask { n, .. } => *n,
        other => panic!("expected a request for the page, found {other:?}"),
    }
}

#[test]
fn p4_23_a_valid_request_goes_to_the_page_and_its_signature_goes_back() {
    let mut f = fixture();
    let request = f.good(&hash(1));
    let verdict = f.engine.request(&request);
    assert_eq!(
        verdict,
        Verdict::Ask { n: 1, message: RelayMessage::Sign { n: 1, index: 0, data: request.data.clone() } }
    );
    assert_eq!(f.engine.next_answer(), None, "the answer waits for the page");
    let sig = f.run.sign(&request.data);
    f.engine.reply(&RelayMessage::Signature { n: 1, sig: sig.clone() });
    assert_eq!(f.engine.next_answer(), Some(SignAnswer::Signature(sig)));
    assert_eq!(f.engine.next_answer(), None);
    assert_eq!(f.engine.asked(0), 1);
}

#[test]
fn p4_23_check_1_a_host_key_that_is_not_pinned_for_that_host_is_refused() {
    let mut f = fixture();
    let mut request = f.good(&hash(1));
    // The key signs the hash well, but the host 0 does not pin it.
    request.host_key = f.other_host.blob();
    request.host_signature = f.other_host.sign(&request.exchange_hash);
    assert_eq!(f.engine.request(&request), Verdict::Refuse(REASON_HOST_KEY));
    // A blob that is not a key.
    request.host_key = vec![1, 2, 3];
    assert_eq!(f.engine.request(&request), Verdict::Refuse(REASON_HOST_KEY));
    // The host 1 pins both keys.
    let mut ok = f.good(&hash(2));
    ok.index = 1;
    ok.host_key = f.other_host.blob();
    ok.host_signature = f.other_host.sign(&ok.exchange_hash);
    let run_blob = f.run.blob();
    ok.data = Data { user: "admin", ..Data::of(&ok.exchange_hash, &run_blob) }.bytes();
    assert_eq!(asked(&f.engine.request(&ok)), 1);
}

#[test]
fn p4_23_check_2_a_host_signature_that_is_not_valid_is_refused() {
    let mut f = fixture();
    let mut request = f.good(&hash(1));
    request.host_signature = f.host.sign(b"another exchange hash");
    assert_eq!(f.engine.request(&request), Verdict::Refuse(REASON_HOST_KEY));
    request.host_signature = f.other_host.sign(&request.exchange_hash);
    assert_eq!(f.engine.request(&request), Verdict::Refuse(REASON_HOST_KEY));
    request.host_signature = Vec::new();
    assert_eq!(f.engine.request(&request), Verdict::Refuse(REASON_HOST_KEY));
}

#[test]
fn p4_23_check_3_the_data_must_be_the_user_authentication_of_that_host_and_that_key() {
    let mut f = fixture();
    let h = hash(1);
    let run_blob = f.run.blob();
    let other_blob = f.other_host.blob();
    let cases: Vec<(&str, Data)> = vec![
        ("another user", Data { user: "admin", ..Data::of(&h, &run_blob) }),
        ("an empty user", Data { user: "", ..Data::of(&h, &run_blob) }),
        ("another key", Data::of(&h, &other_blob)),
        ("another hash", Data::of(b"not the exchange hash", &run_blob)),
        ("another message", Data { message: 51, ..Data::of(&h, &run_blob) }),
        ("another service", Data { service: "ssh-userauth", ..Data::of(&h, &run_blob) }),
        ("another method", Data { method: "password", ..Data::of(&h, &run_blob) }),
        ("a false boolean", Data { boolean: false, ..Data::of(&h, &run_blob) }),
        ("an algorithm of another type", Data { algorithm: "ecdsa-sha2-nistp256", ..Data::of(&h, &run_blob) }),
        ("ssh-rsa", Data { algorithm: "ssh-rsa", ..Data::of(&h, &run_blob) }),
        ("a byte after the key", Data { tail: b"\0", ..Data::of(&h, &run_blob) }),
    ];
    for (name, data) in cases {
        let request = f.request(0, &h, data.bytes());
        assert_eq!(f.engine.request(&request), Verdict::Refuse(REASON_AUTH), "{name}");
    }
    // The user of the host 1 is another one: the data for the user of the host 0 fails there.
    let mut wrong_host = f.good(&h);
    wrong_host.index = 1;
    assert_eq!(f.engine.request(&wrong_host), Verdict::Refuse(REASON_AUTH));
    // A cut of the good data is refused at each length.
    let good = f.good(&h);
    for cut in 0..good.data.len() {
        let mut request = good.clone();
        request.data.truncate(cut);
        assert_eq!(f.engine.request(&request), Verdict::Refuse(REASON_AUTH), "cut at {cut}");
    }
    // A host that the input does not name.
    let mut unknown = f.good(&h);
    unknown.index = 9;
    assert_eq!(f.engine.request(&unknown), Verdict::Refuse(REASON_AUTH));
    // After all these refusals the good request still passes: no refusal used the exchange hash.
    assert_eq!(asked(&f.engine.request(&good)), 1);
}

#[test]
fn p4_23_check_4_one_request_for_each_exchange_hash() {
    let mut f = fixture();
    let first = f.good(&hash(1));
    assert_eq!(asked(&f.engine.request(&first)), 1);
    assert_eq!(f.engine.request(&first), Verdict::Refuse(REASON_AUTH));
    // Also after the reply of the page.
    f.engine.reply(&RelayMessage::Signature { n: 1, sig: f.run.sign(&first.data) });
    assert_eq!(f.engine.request(&first), Verdict::Refuse(REASON_AUTH));
    // Another hash gets the next number.
    assert_eq!(asked(&f.engine.request(&f.good(&hash(2)))), 2);
}

#[test]
fn p4_23_check_5_a_signature_of_the_page_that_is_not_valid_is_refused() {
    let mut f = fixture();
    let data = f.good(&hash(1)).data;
    let other = HostPair::new();
    let bad_sigs: Vec<(&str, Vec<u8>)> = vec![
        ("another key", other.sign(&data)),
        ("other data", f.run.sign(b"other data")),
        ("a name of another algorithm", {
            let good = f.run.sign(&data);
            let mut r = Reader::new(&good);
            r.text().unwrap();
            let raw = r.string().unwrap().to_vec();
            let mut w = Writer::new();
            w.text("ssh-rsa").string(&raw);
            w.into_bytes()
        }),
        ("a byte after the blob", {
            let mut s = f.run.sign(&data);
            s.push(0);
            s
        }),
        ("an empty blob", Vec::new()),
    ];
    for (i, (name, sig)) in bad_sigs.into_iter().enumerate() {
        let h = hash(10 + i as u8);
        let request = f.good(&h);
        let n = asked(&f.engine.request(&request));
        f.engine.reply(&RelayMessage::Signature { n, sig });
        assert_eq!(f.engine.next_answer(), Some(SignAnswer::Refused(REASON_AUTH.to_string())), "{name}");
    }
}

#[test]
fn p4_23_the_signer_counts_the_signatures_of_each_host_and_refuses_at_the_cap() {
    let mut f = fixture_with(Limits { max_per_host: 2, max_open: 8 });
    for i in 1..=2u8 {
        let n = asked(&f.engine.request(&f.good(&hash(i))));
        f.engine.reply(&RelayMessage::Signature { n, sig: f.run.sign(&f.good(&hash(i)).data) });
        assert!(matches!(f.engine.next_answer(), Some(SignAnswer::Signature(_))));
    }
    assert_eq!(f.engine.request(&f.good(&hash(3))), Verdict::Refuse(REASON_LIMIT));
    assert_eq!(f.engine.next_answer(), Some(SignAnswer::Refused(REASON_LIMIT.to_string())));
    // The cap is for one host: the host 1 is still open.
    let mut other = f.good(&hash(4));
    other.index = 1;
    let run_blob = f.run.blob();
    other.data = Data { user: "admin", ..Data::of(&other.exchange_hash, &run_blob) }.bytes();
    assert_eq!(asked(&f.engine.request(&other)), 3);
}

#[test]
fn p4_24_the_open_requests_are_bounded_and_a_refusal_for_the_bound_has_the_reason_limit() {
    let mut f = fixture_with(Limits { max_per_host: 16, max_open: 2 });
    assert_eq!(asked(&f.engine.request(&f.good(&hash(1)))), 1);
    assert_eq!(asked(&f.engine.request(&f.good(&hash(2)))), 2);
    assert_eq!(f.engine.request(&f.good(&hash(3))), Verdict::Refuse(REASON_LIMIT));
    assert_eq!(f.engine.waiting(), vec![1, 2]);
    // A reply frees a place. The refusal of the hash 3 did not use it.
    f.engine.reply(&RelayMessage::Signature { n: 1, sig: f.run.sign(&f.good(&hash(1)).data) });
    assert_eq!(asked(&f.engine.request(&f.good(&hash(3)))), 3);
}

#[test]
fn p4_24_the_data_has_8192_bytes_at_most_and_a_longer_request_is_refused_with_limit() {
    // The name of the user fills the data: the hash has 32 bytes, as the check of the hash wants (4.23).
    let (host, other_host, run) = (HostPair::new(), HostPair::new(), HostPair::new());
    let base = Data::of(&[7u8; 32], &run.blob()).bytes().len();
    for (extra, expected_limit) in [(MAX_DATA_BYTES - base, false), (MAX_DATA_BYTES - base + 1, true)] {
        let user = "u".repeat(USER.len() + extra);
        let mut pinned = input(&host, &other_host, &run);
        pinned.hosts[0].user = user.clone();
        let mut engine = Engine::new(&pinned, Limits { max_per_host: 16, max_open: 8 }).unwrap();
        let h = vec![7u8; 32];
        let data = Data { user: &user, ..Data::of(&h, &run.blob()) }.bytes();
        assert_eq!(data.len(), if expected_limit { MAX_DATA_BYTES + 1 } else { MAX_DATA_BYTES });
        let request = SignRequest {
            index: 0,
            host_key: host.blob(),
            exchange_hash: h.clone(),
            host_signature: host.sign(&h),
            data,
        };
        let verdict = engine.request(&request);
        if expected_limit {
            assert_eq!(verdict, Verdict::Refuse(REASON_LIMIT));
        } else {
            assert_eq!(asked(&verdict), 1);
        }
    }
}

/// 4.23: the boolean of the data is the byte 1 and no other byte. The data that the page signs has this form, so
/// another byte is a form that the page never signs.
#[test]
fn p4_23_the_boolean_of_the_data_is_exactly_the_byte_1() {
    let mut f = fixture();
    let h = hash(1);
    let mut data = Data::of(&h, &f.run.blob()).bytes();
    let at = data.len() - f.run.blob().len() - 4 - "ssh-ed25519".len() - 4 - 1;
    assert_eq!(data[at], 1, "the byte of the boolean");
    for byte in [0u8, 2, 0x80, 0xff] {
        data[at] = byte;
        assert_eq!(f.engine.request(&f.request(0, &h, data.clone())), Verdict::Refuse(REASON_AUTH), "byte {byte}");
    }
    data[at] = 1;
    assert_eq!(asked(&f.engine.request(&f.request(0, &h, data))), 1);
}

/// 4.23: the exchange hash has 32, 48 or 64 bytes. Another length is refused with `auth`.
#[test]
fn p4_23_the_exchange_hash_has_32_48_or_64_bytes() {
    let mut f = fixture();
    for len in [0usize, 1, 31, 33, 47, 49, 63, 65, 128] {
        let h = vec![9u8; len];
        let verdict = f.engine.request(&f.good(&h));
        assert_eq!(verdict, Verdict::Refuse(REASON_AUTH), "length {len}");
    }
    for (i, len) in [32usize, 48, 64].into_iter().enumerate() {
        let h = vec![i as u8 + 20; len];
        assert_eq!(asked(&f.engine.request(&f.good(&h))), i as u64 + 1, "length {len}");
    }
}

/// 4.24: the refusals that wait behind an open request have a bound of 4 x the open bound. Above it the engine
/// tells the service to end.
#[test]
fn p4_24_the_queue_of_the_refusals_has_a_bound_and_above_it_the_signer_ends() {
    let mut f = fixture_with(Limits { max_per_host: 16, max_open: 2 });
    assert_eq!(asked(&f.engine.request(&f.good(&hash(1)))), 1);
    assert_eq!(asked(&f.engine.request(&f.good(&hash(2)))), 2);
    // Eight refusals fit: 4 x 2. The open requests hold the line, so none goes out.
    for i in 0..8u8 {
        assert_eq!(f.engine.request(&f.good(&hash(10 + i))), Verdict::Refuse(REASON_LIMIT));
        assert!(!f.engine.overflowed(), "refusal {i}");
    }
    assert_eq!(f.engine.request(&f.good(&hash(30))), Verdict::Refuse(REASON_LIMIT));
    assert!(f.engine.overflowed());
}

#[test]
fn p4_24_the_counter_starts_at_1_and_a_reply_nobody_waits_for_is_ignored() {
    let mut f = fixture();
    let first = f.good(&hash(1));
    assert_eq!(asked(&f.engine.request(&first)), 1);
    // A number that was never given, the number 0 and a number above.
    for n in [0u64, 2, 99, u64::MAX] {
        f.engine.reply(&RelayMessage::Signature { n, sig: f.run.sign(&first.data) });
        f.engine.reply(&RelayMessage::Refused { n, reason: SignRefusal::Replay });
    }
    assert_eq!(f.engine.next_answer(), None, "no reply of a wrong number has an effect");
    assert_eq!(f.engine.waiting(), vec![1]);
    // The reply to 1 counts one time: the first reply wins.
    let sig = f.run.sign(&first.data);
    f.engine.reply(&RelayMessage::Signature { n: 1, sig: sig.clone() });
    f.engine.reply(&RelayMessage::Refused { n: 1, reason: SignRefusal::CapReached });
    f.engine.reply(&RelayMessage::Signature { n: 1, sig: vec![1] });
    assert_eq!(f.engine.next_answer(), Some(SignAnswer::Signature(sig)));
    assert_eq!(f.engine.next_answer(), None);
    // The messages that are not replies change nothing.
    f.engine.reply(&RelayMessage::State(RelayState::Detached));
    assert_eq!(f.engine.waiting(), Vec::<u64>::new());
}

#[test]
fn p4_24_a_refusal_of_the_page_gives_a_refusal_for_the_broker() {
    let mut f = fixture();
    let n = asked(&f.engine.request(&f.good(&hash(1))));
    f.engine.reply(&RelayMessage::Refused { n, reason: SignRefusal::HostNotApproved });
    assert_eq!(f.engine.next_answer(), Some(SignAnswer::Refused(REASON_AUTH.to_string())));
}

#[test]
fn p4_24_the_answers_go_to_the_broker_in_the_order_of_its_requests() {
    let mut f = fixture();
    let first = f.good(&hash(1));
    assert_eq!(asked(&f.engine.request(&first)), 1);
    // The second request is refused at once, but its answer waits behind the first.
    assert_eq!(f.engine.request(&f.good(&hash(1))), Verdict::Refuse(REASON_AUTH));
    assert_eq!(asked(&f.engine.request(&f.good(&hash(2)))), 2);
    f.engine.reply(&RelayMessage::Signature { n: 2, sig: f.run.sign(&f.good(&hash(2)).data) });
    assert_eq!(f.engine.next_answer(), None, "the first request has no answer");
    f.engine.expire(1);
    let answers: Vec<SignAnswer> = std::iter::from_fn(|| f.engine.next_answer()).collect();
    assert_eq!(answers.len(), 3);
    assert_eq!(answers[0], SignAnswer::Refused(REASON_AUTH.to_string()));
    assert_eq!(answers[1], SignAnswer::Refused(REASON_AUTH.to_string()));
    assert!(matches!(answers[2], SignAnswer::Signature(_)));
}

#[test]
fn p4_24_the_state_done_ends_the_waiting_requests_and_refuses_the_new_ones() {
    let mut f = fixture();
    assert_eq!(asked(&f.engine.request(&f.good(&hash(1)))), 1);
    f.engine.set_done();
    assert_eq!(f.engine.next_answer(), Some(SignAnswer::Refused(REASON_AUTH.to_string())));
    assert_eq!(f.engine.request(&f.good(&hash(2))), Verdict::Refuse(REASON_AUTH));
    assert_eq!(f.engine.waiting(), Vec::<u64>::new());
}

#[test]
fn p4_23_the_input_needs_a_valid_run_key_and_valid_pinned_keys() {
    let (host, other, run) = (HostPair::new(), HostPair::new(), HostPair::new());
    let limits = Limits { max_per_host: 1, max_open: 1 };
    let mut bad_run = input(&host, &other, &run);
    bad_run.run_key = vec![0; 3];
    assert!(Engine::new(&bad_run, limits).is_err());
    let mut bad_key = input(&host, &other, &run);
    bad_key.hosts[0].keys.push(vec![1]);
    assert!(Engine::new(&bad_key, limits).is_err());
    let mut twice = input(&host, &other, &run);
    twice.hosts[1].index = 0;
    assert!(Engine::new(&twice, limits).is_err());
    assert!(Engine::new(&input(&host, &other, &run), limits).is_ok());
}
