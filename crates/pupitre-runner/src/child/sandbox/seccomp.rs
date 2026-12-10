// SPDX-License-Identifier: MIT OR Apache-2.0
//! The seccomp filter of 4.20 (step 6), built by the code of the project.
//!
//! The filter is a classic BPF program. A table of the specification gives each decision, so this
//! module builds the program itself and does not use a rule compiler: the program must check the
//! x32 bit of the call number, the flags of `clone` and three arguments of `socket`. The module
//! does no system call. The function `apply` of `apply.rs` loads the program into the kernel.
//!
//! The decisions, in this order:
//!
//! 1. The architecture is not the one of the binary: kill the process.
//! 2. The call number has the x32 bit (x86-64 only): kill the process.
//! 3. A call that a playbook does not need: `EPERM`.
//! 4. `clone3`: `ENOSYS`, so the C library uses `clone`.
//! 5. `clone` with a flag `CLONE_NEW*`: `EPERM`.
//! 6. `socket` with arguments outside the list: `EAFNOSUPPORT`.
//! 7. Each other call: allowed.

use super::rules::SocketPolicy;

/// `AUDIT_ARCH_X86_64`
pub const AUDIT_ARCH_X86_64: u32 = 0xC000_003E;
/// `AUDIT_ARCH_AARCH64`
pub const AUDIT_ARCH_AARCH64: u32 = 0xC000_00B7;

/// `SECCOMP_RET_KILL_PROCESS`
pub const RET_KILL_PROCESS: u32 = 0x8000_0000;
/// `SECCOMP_RET_ERRNO`, without the errno.
pub const RET_ERRNO: u32 = 0x0005_0000;
/// `SECCOMP_RET_ALLOW`
pub const RET_ALLOW: u32 = 0x7fff_0000;

/// The bit of the x32 call numbers.
const X32_SYSCALL_BIT: u32 = 0x4000_0000;

const EPERM: u32 = 1;
const ENOSYS: u32 = 38;
const EAFNOSUPPORT: u32 = 97;

/// The flags `CLONE_NEW*` of `clone` that a child never uses: `CLONE_NEWTIME` (a bit that `clone`
/// reads as a signal number that is not valid), `CLONE_NEWNS`, `CLONE_NEWCGROUP`, `CLONE_NEWUTS`,
/// `CLONE_NEWIPC`, `CLONE_NEWUSER`, `CLONE_NEWPID` and `CLONE_NEWNET`.
pub const CLONE_NEW_MASK: u32 =
    0x0000_0080 | 0x0002_0000 | 0x0200_0000 | 0x0400_0000 | 0x0800_0000 | 0x1000_0000 | 0x2000_0000 | 0x4000_0000;

const AF_UNIX: u32 = 1;
const AF_INET: u32 = 2;
const AF_INET6: u32 = 10;
const AF_NETLINK: u32 = 16;
const SOCK_STREAM: u32 = 1;
const SOCK_DGRAM: u32 = 2;
const SOCK_NONBLOCK: u32 = 0x800;
const SOCK_CLOEXEC: u32 = 0x8_0000;
const IPPROTO_TCP: u32 = 6;
const IPPROTO_UDP: u32 = 17;
const NETLINK_ROUTE: u32 = 0;

/// The architectures of the binary (4.20).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    /// `AUDIT_ARCH_X86_64`
    X86_64,
    /// `AUDIT_ARCH_AARCH64`
    Aarch64,
}

impl Arch {
    /// The architecture of this binary, or `None` on another one.
    pub const fn host() -> Option<Arch> {
        if cfg!(target_arch = "x86_64") {
            Some(Arch::X86_64)
        } else if cfg!(target_arch = "aarch64") {
            Some(Arch::Aarch64)
        } else {
            None
        }
    }

    /// The value of `seccomp_data.arch`.
    pub const fn audit(self) -> u32 {
        match self {
            Arch::X86_64 => AUDIT_ARCH_X86_64,
            Arch::Aarch64 => AUDIT_ARCH_AARCH64,
        }
    }
}

/// One instruction of classic BPF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Insn {
    /// The operation code.
    pub code: u16,
    /// The jump offset when the test is true.
    pub jt: u8,
    /// The jump offset when the test is false.
    pub jf: u8,
    /// The constant.
    pub k: u32,
}

const BPF_LD_W_ABS: u16 = 0x20;
const BPF_ALU_AND_K: u16 = 0x54;
const BPF_JMP_JEQ_K: u16 = 0x15;
const BPF_JMP_JSET_K: u16 = 0x45;
const BPF_RET_K: u16 = 0x06;

/// The offsets of `struct seccomp_data`. The two supported architectures are little endian, so
/// the low word of an argument is at the offset of the argument.
const OFFSET_NR: u32 = 0;
const OFFSET_ARCH: u32 = 4;
const OFFSET_ARGS: u32 = 16;

fn arg(index: u32) -> u32 {
    OFFSET_ARGS + 8 * index
}

/// A target of a jump: the next instruction or a label.
#[derive(Clone, Copy)]
enum To {
    Next,
    Label(usize),
}

enum Op {
    Load(u32),
    And(u32),
    Eq(u32, To, To),
    Set(u32, To, To),
    Ret(u32),
    Mark(usize),
}

/// The labels of the final returns.
const L_ALLOW: usize = 0;
const L_EPERM: usize = 1;
const L_ENOSYS: usize = 2;
const L_AFNOSUPPORT: usize = 3;
const L_KILL: usize = 4;
/// The first label of the code of a block.
const L_FIRST_FREE: usize = 5;

/// The calls that a playbook does not need: `EPERM` (4.20).
pub fn denied_calls() -> Vec<(&'static str, u32)> {
    macro_rules! calls {
        ($($name:ident),* $(,)?) => {
            vec![$((stringify!($name), libc::$name as u32)),*]
        };
    }
    calls![
        SYS_ptrace,
        SYS_process_vm_readv,
        SYS_process_vm_writev,
        SYS_unshare,
        SYS_setns,
        SYS_mount,
        SYS_umount2,
        SYS_pivot_root,
        SYS_chroot,
        SYS_bpf,
        SYS_perf_event_open,
        SYS_userfaultfd,
        SYS_keyctl,
        SYS_add_key,
        SYS_request_key,
        SYS_io_uring_setup,
        SYS_io_uring_enter,
        SYS_io_uring_register,
        SYS_kexec_load,
        SYS_kexec_file_load,
        SYS_init_module,
        SYS_finit_module,
        SYS_delete_module,
        SYS_open_by_handle_at,
        SYS_name_to_handle_at,
        SYS_pidfd_getfd,
        SYS_kcmp,
    ]
}

/// Build the filter of 4.20 for the sockets of a phase. The filter is for the architecture of
/// the binary.
pub fn build(arch: Arch, sockets: SocketPolicy) -> Result<Vec<Insn>, String> {
    if Some(arch) != Arch::host() {
        return Err("the filter can be built for the architecture of the binary only".to_string());
    }
    let mut ops: Vec<Op> = Vec::new();
    let mut next_label = L_FIRST_FREE;
    let mut label = || {
        next_label += 1;
        next_label - 1
    };

    // 1. The architecture.
    let arch_ok = label();
    ops.push(Op::Load(OFFSET_ARCH));
    ops.push(Op::Eq(arch.audit(), To::Label(arch_ok), To::Label(L_KILL)));
    ops.push(Op::Mark(arch_ok));
    ops.push(Op::Load(OFFSET_NR));

    // 2. The bit of x32.
    if arch == Arch::X86_64 {
        ops.push(Op::Set(X32_SYSCALL_BIT, To::Label(L_KILL), To::Next));
    }

    // 3. The calls that a playbook does not need.
    for (_, number) in denied_calls() {
        ops.push(Op::Eq(number, To::Label(L_EPERM), To::Next));
    }

    // 3b. `listen`: only the phase `ssh` has it. Landlock of ABI 6 has no hook on `listen` (4.20).
    if !sockets.listen {
        ops.push(Op::Eq(libc::SYS_listen as u32, To::Label(L_EPERM), To::Next));
    }

    // 4. `clone3`.
    ops.push(Op::Eq(libc::SYS_clone3 as u32, To::Label(L_ENOSYS), To::Next));

    // 5 and 6. The calls with a block of their own.
    let clone_block = label();
    let socket_block = label();
    ops.push(Op::Eq(libc::SYS_clone as u32, To::Label(clone_block), To::Next));
    ops.push(Op::Eq(libc::SYS_socket as u32, To::Label(socket_block), To::Next));
    // 7. The other calls.
    ops.push(Op::Ret(RET_ALLOW));

    ops.push(Op::Mark(clone_block));
    ops.push(Op::Load(arg(0)));
    ops.push(Op::Set(CLONE_NEW_MASK, To::Label(L_EPERM), To::Label(L_ALLOW)));

    ops.push(Op::Mark(socket_block));
    socket_block_ops(&mut ops, &mut label, sockets);

    // The final returns.
    for (mark, value) in [
        (L_ALLOW, RET_ALLOW),
        (L_EPERM, RET_ERRNO | EPERM),
        (L_ENOSYS, RET_ERRNO | ENOSYS),
        (L_AFNOSUPPORT, RET_ERRNO | EAFNOSUPPORT),
        (L_KILL, RET_KILL_PROCESS),
    ] {
        ops.push(Op::Mark(mark));
        ops.push(Op::Ret(value));
    }
    assemble(&ops)
}

/// The block of `socket`. `A` holds the number of the call at the start. The block never falls
/// through: each path ends in a jump to a final return.
fn socket_block_ops(ops: &mut Vec<Op>, label: &mut impl FnMut() -> usize, sockets: SocketPolicy) {
    if !sockets.unix && !sockets.inet {
        ops.push(Op::Eq(0, To::Label(L_AFNOSUPPORT), To::Label(L_AFNOSUPPORT)));
        return;
    }
    let (inet, netlink, stream, dgram) = (label(), label(), label(), label());
    ops.push(Op::Load(arg(0)));
    if sockets.unix {
        // Any type and any protocol: the main phase and the phase `ssh` only (4.20).
        ops.push(Op::Eq(AF_UNIX, To::Label(L_ALLOW), To::Next));
    }
    if sockets.inet {
        ops.push(Op::Eq(AF_INET, To::Label(inet), To::Next));
        ops.push(Op::Eq(AF_INET6, To::Label(inet), To::Next));
        ops.push(Op::Eq(AF_NETLINK, To::Label(netlink), To::Label(L_AFNOSUPPORT)));
    } else {
        ops.push(Op::Eq(0, To::Label(L_AFNOSUPPORT), To::Label(L_AFNOSUPPORT)));
        return;
    }
    // `AF_NETLINK` with `NETLINK_ROUTE`, for the name resolution of the C library.
    ops.push(Op::Mark(netlink));
    ops.push(Op::Load(arg(2)));
    ops.push(Op::Eq(NETLINK_ROUTE, To::Label(L_ALLOW), To::Label(L_AFNOSUPPORT)));
    // `AF_INET` and `AF_INET6`: the type with no flag `SOCK_NONBLOCK` or `SOCK_CLOEXEC`.
    ops.push(Op::Mark(inet));
    ops.push(Op::Load(arg(1)));
    ops.push(Op::And(!(SOCK_NONBLOCK | SOCK_CLOEXEC)));
    ops.push(Op::Eq(SOCK_STREAM, To::Label(stream), To::Next));
    ops.push(Op::Eq(SOCK_DGRAM, To::Label(dgram), To::Label(L_AFNOSUPPORT)));
    ops.push(Op::Mark(stream));
    ops.push(Op::Load(arg(2)));
    ops.push(Op::Eq(0, To::Label(L_ALLOW), To::Next));
    ops.push(Op::Eq(IPPROTO_TCP, To::Label(L_ALLOW), To::Label(L_AFNOSUPPORT)));
    ops.push(Op::Mark(dgram));
    ops.push(Op::Load(arg(2)));
    ops.push(Op::Eq(0, To::Label(L_ALLOW), To::Next));
    ops.push(Op::Eq(IPPROTO_UDP, To::Label(L_ALLOW), To::Label(L_AFNOSUPPORT)));
}

/// Resolve the labels. A jump of classic BPF goes forward by at most 255 instructions.
fn assemble(ops: &[Op]) -> Result<Vec<Insn>, String> {
    let mut position_of_label = std::collections::BTreeMap::new();
    let mut count = 0usize;
    for op in ops {
        match op {
            Op::Mark(l) => {
                if position_of_label.insert(*l, count).is_some() {
                    return Err(format!("label {l} is marked two times"));
                }
            }
            _ => count += 1,
        }
    }
    let mut program = Vec::with_capacity(count);
    let offset = |to: To, here: usize| -> Result<u8, String> {
        match to {
            To::Next => Ok(0),
            To::Label(l) => {
                let target = *position_of_label.get(&l).ok_or_else(|| format!("label {l} is not marked"))?;
                let delta = target.checked_sub(here + 1).ok_or_else(|| format!("label {l} is behind a jump"))?;
                u8::try_from(delta).map_err(|_| format!("the jump to label {l} is {delta} instructions long"))
            }
        }
    };
    for op in ops {
        let here = program.len();
        let insn = match op {
            Op::Mark(_) => continue,
            Op::Load(k) => Insn { code: BPF_LD_W_ABS, jt: 0, jf: 0, k: *k },
            Op::And(k) => Insn { code: BPF_ALU_AND_K, jt: 0, jf: 0, k: *k },
            Op::Eq(k, t, f) => Insn { code: BPF_JMP_JEQ_K, jt: offset(*t, here)?, jf: offset(*f, here)?, k: *k },
            Op::Set(k, t, f) => Insn { code: BPF_JMP_JSET_K, jt: offset(*t, here)?, jf: offset(*f, here)?, k: *k },
            Op::Ret(k) => Insn { code: BPF_RET_K, jt: 0, jf: 0, k: *k },
        };
        program.push(insn);
    }
    if program.is_empty() || program.len() > 4096 {
        return Err(format!("the program has {} instructions", program.len()));
    }
    Ok(program)
}

/// The data of one system call, as the kernel gives it to the filter.
#[derive(Debug, Clone, Copy)]
pub struct CallData {
    /// The call number.
    pub nr: u32,
    /// The architecture.
    pub arch: u32,
    /// The six arguments.
    pub args: [u64; 6],
}

/// Run a filter on the data of a call, as the kernel does. This is the reference of the tests.
pub fn evaluate(program: &[Insn], call: CallData) -> Result<u32, String> {
    let word = |offset: u32| -> Result<u32, String> {
        match offset {
            0 => Ok(call.nr),
            4 => Ok(call.arch),
            o if (16..64).contains(&o) && (o - 16) % 8 == 0 => Ok(call.args[((o - 16) / 8) as usize] as u32),
            o => Err(format!("the program reads the offset {o}")),
        }
    };
    let mut a: u32 = 0;
    let mut pc = 0usize;
    for _ in 0..program.len() + 1 {
        let insn = program.get(pc).ok_or_else(|| format!("the program ends at {pc}"))?;
        match insn.code {
            BPF_LD_W_ABS => a = word(insn.k)?,
            BPF_ALU_AND_K => a &= insn.k,
            BPF_JMP_JEQ_K => pc += usize::from(if a == insn.k { insn.jt } else { insn.jf }),
            BPF_JMP_JSET_K => pc += usize::from(if a & insn.k != 0 { insn.jt } else { insn.jf }),
            BPF_RET_K => return Ok(insn.k),
            other => return Err(format!("the code {other:#x} is not known")),
        }
        pc += 1;
    }
    Err("the program does not end".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host() -> Arch {
        Arch::host().expect("the tests run on x86-64 or aarch64")
    }

    fn run(program: &[Insn], nr: i64, args: [u64; 6]) -> u32 {
        evaluate(program, CallData { nr: nr as u32, arch: host().audit(), args }).unwrap()
    }

    fn main_filter() -> Vec<Insn> {
        build(host(), SocketPolicy { unix: true, inet: true, listen: false }).unwrap()
    }

    fn render_filter() -> Vec<Insn> {
        build(host(), SocketPolicy { unix: false, inet: true, listen: false }).unwrap()
    }

    fn socket(program: &[Insn], domain: u64, kind: u64, protocol: u64) -> u32 {
        run(program, libc::SYS_socket, [domain, kind, protocol, 0, 0, 0])
    }

    const ERRNO_EPERM: u32 = RET_ERRNO | 1;
    const ERRNO_ENOSYS: u32 = RET_ERRNO | 38;
    const ERRNO_AFNOSUPPORT: u32 = RET_ERRNO | 97;

    /// 4.20: the architecture of each call is checked, and another one kills the process.
    #[test]
    fn another_architecture_kills_the_process() {
        let program = main_filter();
        let other = if host() == Arch::X86_64 { AUDIT_ARCH_AARCH64 } else { AUDIT_ARCH_X86_64 };
        let call = CallData { nr: libc::SYS_read as u32, arch: other, args: [0; 6] };
        assert_eq!(evaluate(&program, call).unwrap(), RET_KILL_PROCESS);
        // The i386 architecture is another value of the same field: the call `socket` of an i386 binary.
        let i386 = CallData { nr: 359, arch: 0x4000_0003, args: [0; 6] };
        assert_eq!(evaluate(&program, i386).unwrap(), RET_KILL_PROCESS);
    }

    /// 4.20: a number with the bit of x32 kills the process (x86-64 only).
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn the_x32_bit_kills_the_process() {
        let program = main_filter();
        for nr in [libc::SYS_read as u32 | X32_SYSCALL_BIT, libc::SYS_ptrace as u32 | X32_SYSCALL_BIT, X32_SYSCALL_BIT]
        {
            let call = CallData { nr, arch: AUDIT_ARCH_X86_64, args: [0; 6] };
            assert_eq!(evaluate(&program, call).unwrap(), RET_KILL_PROCESS, "{nr:#x}");
        }
    }

    /// 4.20: each call of the list gets `EPERM`, and the other calls pass.
    #[test]
    fn the_calls_of_the_list_get_eperm() {
        let program = main_filter();
        let calls = denied_calls();
        assert_eq!(calls.len(), 27, "the list of 4.20 has 27 calls");
        for (name, nr) in &calls {
            assert_eq!(run(&program, i64::from(*nr), [0; 6]), ERRNO_EPERM, "{name}");
        }
        for nr in [
            libc::SYS_read,
            libc::SYS_write,
            libc::SYS_openat,
            libc::SYS_execve,
            libc::SYS_socketpair,
            libc::SYS_setsid,
            libc::SYS_prctl,
            libc::SYS_landlock_create_ruleset,
        ] {
            assert_eq!(run(&program, nr, [0; 6]), RET_ALLOW, "{nr}");
        }
    }

    /// 4.20: `clone3` gives `ENOSYS`, so the C library uses `clone`.
    #[test]
    fn clone3_gives_enosys() {
        assert_eq!(run(&main_filter(), libc::SYS_clone3, [0; 6]), ERRNO_ENOSYS);
    }

    /// 4.20: `clone` with a flag `CLONE_NEW*` gets `EPERM`; the flags of a thread and of a fork pass.
    #[test]
    fn clone_with_a_namespace_flag_gets_eperm() {
        let program = main_filter();
        let sigchld = 17u64;
        let new_flags =
            [0x0002_0000u64, 0x0200_0000, 0x0400_0000, 0x0800_0000, 0x1000_0000, 0x2000_0000, 0x4000_0000, 0x80];
        for flag in new_flags {
            assert_eq!(run(&program, libc::SYS_clone, [flag | sigchld, 0, 0, 0, 0, 0]), ERRNO_EPERM, "{flag:#x}");
        }
        // The flags of a fork and of a thread of the C library.
        assert_eq!(run(&program, libc::SYS_clone, [sigchld, 0, 0, 0, 0, 0]), RET_ALLOW);
        let thread = 0x0000_0100
            | 0x0000_0200
            | 0x0000_0400
            | 0x0000_0800
            | 0x0001_0000
            | 0x0004_0000
            | 0x0020_0000
            | 0x0040_0000;
        assert_eq!(run(&program, libc::SYS_clone, [thread, 0, 0, 0, 0, 0]), RET_ALLOW);
        // Only the low word of the flags counts: the kernel drops the high word.
        assert_eq!(run(&program, libc::SYS_clone, [1 << 40 | sigchld, 0, 0, 0, 0, 0]), RET_ALLOW);
    }

    /// 4.20: the list of `socket`: UDP and TCP with the protocol 0 or the protocol of the type,
    /// the route netlink, and `AF_UNIX` where permitted. The flags of the type are masked.
    #[test]
    fn the_list_of_socket_permits_udp_tcp_and_route_netlink() {
        let main = main_filter();
        let flags = SOCK_NONBLOCK | SOCK_CLOEXEC;
        for domain in [u64::from(AF_INET), u64::from(AF_INET6)] {
            for add in [0, u64::from(SOCK_CLOEXEC), u64::from(flags)] {
                for protocol in [0, u64::from(IPPROTO_TCP)] {
                    assert_eq!(socket(&main, domain, u64::from(SOCK_STREAM) | add, protocol), RET_ALLOW);
                }
                for protocol in [0, u64::from(IPPROTO_UDP)] {
                    assert_eq!(socket(&main, domain, u64::from(SOCK_DGRAM) | add, protocol), RET_ALLOW);
                }
            }
        }
        // `AF_NETLINK`, `SOCK_RAW | SOCK_CLOEXEC`, `NETLINK_ROUTE`: the call of `getaddrinfo`.
        assert_eq!(socket(&main, u64::from(AF_NETLINK), 3 | u64::from(SOCK_CLOEXEC), 0), RET_ALLOW);
        assert_eq!(socket(&main, u64::from(AF_NETLINK), 3, 9), ERRNO_AFNOSUPPORT, "NETLINK_AUDIT");
        assert_eq!(socket(&main, u64::from(AF_NETLINK), 3, 15), ERRNO_AFNOSUPPORT, "NETLINK_GENERIC");
    }

    /// 4.20, 7.11: a socket of MPTCP, SCTP and SMC, and the other families, give `EAFNOSUPPORT`
    /// in each phase.
    #[test]
    fn the_other_protocols_get_eafnosupport() {
        for program in [main_filter(), render_filter()] {
            // MPTCP: `IPPROTO_MPTCP` (262) on a stream socket. SCTP: protocol 132. UDP-Lite: 136.
            for protocol in [262u64, 132, 136, 33, 1, 58] {
                assert_eq!(socket(&program, 2, 1, protocol), ERRNO_AFNOSUPPORT, "stream {protocol}");
                assert_eq!(socket(&program, 10, 1, protocol), ERRNO_AFNOSUPPORT, "stream6 {protocol}");
            }
            assert_eq!(socket(&program, 2, 2, 136), ERRNO_AFNOSUPPORT, "UDP-Lite");
            assert_eq!(socket(&program, 2, 2, 6), ERRNO_AFNOSUPPORT, "a datagram of TCP");
            assert_eq!(socket(&program, 2, 1, 17), ERRNO_AFNOSUPPORT, "a stream of UDP");
            // SCTP also uses `SOCK_SEQPACKET` (5). A raw socket and a packet socket give nothing.
            assert_eq!(socket(&program, 2, 5, 132), ERRNO_AFNOSUPPORT, "SCTP");
            assert_eq!(socket(&program, 2, 3, 1), ERRNO_AFNOSUPPORT, "raw ICMP");
            // AF_SMC (43), AF_PACKET (17), AF_VSOCK (40), AF_ALG (38), AF_TIPC (30), AF_BLUETOOTH (31),
            // AF_KEY (15), AF_XDP (44).
            for family in [43u64, 17, 40, 38, 30, 31, 15, 44] {
                assert_eq!(socket(&program, family, 1, 0), ERRNO_AFNOSUPPORT, "family {family}");
            }
            // Any bit of the type outside the two flags.
            assert_eq!(socket(&program, 2, 1 | 0x10, 0), ERRNO_AFNOSUPPORT);
        }
    }

    /// 4.20: `AF_UNIX` is permitted in the main phase and in the phase `ssh`, and nowhere else.
    #[test]
    fn af_unix_is_permitted_only_where_the_phase_says() {
        assert_eq!(socket(&main_filter(), 1, 1, 0), RET_ALLOW);
        assert_eq!(socket(&main_filter(), 1, 2 | u64::from(SOCK_CLOEXEC), 0), RET_ALLOW);
        assert_eq!(socket(&render_filter(), 1, 1, 0), ERRNO_AFNOSUPPORT);
        assert_eq!(socket(&render_filter(), 1, 2, 0), ERRNO_AFNOSUPPORT);
        // `socketpair` stays in each phase.
        assert_eq!(run(&render_filter(), libc::SYS_socketpair, [1, 1, 0, 0, 0, 0]), RET_ALLOW);
    }

    /// 4.22: the signer has no socket, and it keeps `socketpair`.
    #[test]
    fn the_signer_makes_no_socket() {
        let signer = build(host(), SocketPolicy { unix: false, inet: false, listen: false }).unwrap();
        for (domain, kind) in [(1u64, 1u64), (2, 1), (2, 2), (10, 1), (16, 3)] {
            assert_eq!(socket(&signer, domain, kind, 0), ERRNO_AFNOSUPPORT, "{domain} {kind}");
        }
        assert_eq!(run(&signer, libc::SYS_socketpair, [1, 1, 0, 0, 0, 0]), RET_ALLOW);
        assert_eq!(run(&signer, libc::SYS_ptrace, [0; 6]), ERRNO_EPERM);
    }

    /// 4.20: `listen` gives `EPERM` where the policy has no `listen`, and passes in the phase `ssh`. The
    /// call `connect` and the other calls of a socket pass in each phase.
    #[test]
    fn p4_20_listen_gets_eperm_except_in_the_phase_ssh() {
        let with = |unix, inet, listen| build(host(), SocketPolicy { unix, inet, listen }).unwrap();
        for program in [main_filter(), render_filter(), with(false, false, false), with(true, false, false)] {
            assert_eq!(run(&program, libc::SYS_listen, [3, 128, 0, 0, 0, 0]), ERRNO_EPERM);
            assert_eq!(run(&program, libc::SYS_connect, [3, 0, 16, 0, 0, 0]), RET_ALLOW);
            assert_eq!(run(&program, libc::SYS_accept4, [3, 0, 0, 0, 0, 0]), RET_ALLOW);
        }
        let ssh = with(true, true, true);
        assert_eq!(run(&ssh, libc::SYS_listen, [3, 128, 0, 0, 0, 0]), RET_ALLOW);
        // The list of 27 calls stays in force with `listen`.
        assert_eq!(run(&ssh, libc::SYS_ptrace, [0; 6]), ERRNO_EPERM);
    }

    /// The program fits the limits of the kernel: 4096 instructions and jumps of 255.
    #[test]
    fn the_programs_are_small() {
        for sockets in [
            SocketPolicy { unix: true, inet: true, listen: false },
            SocketPolicy { unix: false, inet: true, listen: false },
            SocketPolicy { unix: true, inet: false, listen: false },
            SocketPolicy { unix: false, inet: false, listen: false },
            SocketPolicy { unix: true, inet: true, listen: true },
        ] {
            let program = build(host(), sockets).unwrap();
            assert!(program.len() < 200, "{} instructions", program.len());
        }
    }

    /// The reference evaluator ends on each path of the program (no jump leaves the program).
    #[test]
    fn every_jump_stays_in_the_program() {
        let program = main_filter();
        for (pc, insn) in program.iter().enumerate() {
            if insn.code == BPF_RET_K {
                continue;
            }
            assert!(pc + 1 + usize::from(insn.jt) < program.len(), "{pc}");
            assert!(pc + 1 + usize::from(insn.jf) < program.len(), "{pc}");
        }
    }
}
