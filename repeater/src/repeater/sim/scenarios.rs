use super::*;
use std::{env, println};

fn inject(m: &mut Mesh, id: usize, bytes: Vec<u8>) {
    assert!(m.nodes[id].port.listening.get());
    let p = &m.nodes[id].port;
    p.rx.borrow_mut().push_back((bytes, -92, 24));
    p.due.set(m.time.get());
    m.advance(m.time.get());
}

#[test]
fn relay_and_partition_heal() {
    let mut mesh = Mesh::new(4, 4, 11, 25);
    mesh.send(0, 3, 1);
    mesh.advance(12_000);
    assert_eq!(mesh.stats.delivered, 1);
    assert!(mesh.stats.tx >= 3);
    mesh.partition(Some(2));
    mesh.send(0, 3, 2);
    mesh.advance(25_000);
    assert!(mesh.probes[&2].arrived.is_none());
    mesh.partition(None);
    mesh.send(3, 0, 3);
    mesh.advance(29_999);
    assert!(mesh.probes[&3].arrived.is_some());
}

#[test]
fn hidden_terminals_collide_but_serial_traffic_recovers() {
    let mut m = Mesh::new(3, 3, 7, 0);
    m.send(0, 1, 1);
    m.send(2, 1, 2);
    m.advance(3000);
    assert_eq!((m.stats.delivered, m.stats.collisions), (0, 2));
    m.send(0, 2, 3);
    m.advance(9000);
    assert_eq!(m.stats.delivered, 1);
}

#[test]
fn reject_broken_input_then_forward_a_valid_probe() {
    let mut m = Mesh::new(3, 3, 91, 0);
    let valid = probe(123);
    let before = m.nodes[1].flash.snapshot();
    // Synthetic test inputs only. No radio, packet files or network interface.
    for len in 0..valid.len() {
        inject(&mut m, 1, valid[..len].to_vec());
    }
    assert_eq!(m.nodes[1].port.errors.get() as usize, valid.len());
    m.advance(2000);
    assert_eq!(m.stats.tx, 0);
    assert_eq!(m.nodes[1].flash.snapshot(), before);
    m.send(0, 2, 1);
    m.advance(8000);
    assert_eq!(m.stats.delivered, 1);
}

#[test]
fn replay_does_not_create_another_forward() {
    let mut mesh = Mesh::new(1, 1, 17, 0);
    inject(&mut mesh, 0, probe(4));
    mesh.advance(3000);
    assert_eq!(mesh.stats.tx, 1);
    for _ in 0..32 {
        inject(&mut mesh, 0, probe(4))
    }
    mesh.advance(6000);
    assert_eq!(mesh.stats.tx, 1);
    assert_eq!(mesh.nodes[0].port.duplicates.get(), 32);
    inject(&mut mesh, 0, probe(5));
    mesh.advance(10_000);
    assert_eq!(mesh.stats.tx, 2);
}

#[test]
fn queue_overload_is_bounded_and_drains() {
    let mut m = Mesh::new(2, 2, 5, 0);
    for i in 0..40 {
        m.send(0, 1, i)
    }
    m.advance(25_000);
    assert!(m.stats.peak_queue <= 16);
    assert!(m.nodes[0].port.drops.get() > 0);
    m.send(0, 1, 100);
    m.advance(29_999);
    assert!(m.probes[&100].arrived.is_some());
}

#[test]
fn reboot_aborts_inflight_delivery_but_keeps_configuration() {
    let mut m = Mesh::new(2, 2, 5, 0);
    let before = m.nodes[0].flash.snapshot();
    assert!(!before.is_empty());
    m.send(0, 1, 1);
    m.advance(1);
    m.reset(0, false);
    m.advance(2000);
    assert_eq!(m.stats.delivered, 0);
    assert_eq!(m.nodes[0].flash.snapshot(), before);
    m.send(0, 1, 2);
    m.advance(5000);
    assert_eq!(m.stats.delivered, 1);
}

#[test]
fn battery_outage_and_recharge() {
    let mut m = Mesh::new(2, 2, 5, 0);
    m.nodes[1].charge = IDLE_MW * 1000;
    m.solar_mw = 2500;
    m.advance(2000);
    assert!(m.nodes[1].task.is_none());
    m.advance(12 * HOUR + 50_000);
    assert!(m.nodes[1].task.is_some());
    assert_eq!(m.stats.power_cuts, 1);
    assert_eq!(m.nodes[1].down_ms, 10 * HOUR + CAPACITY / 10 / 2500 - 1000);
    m.send(0, 1, 3);
    m.advance(12 * HOUR + 60_000);
    assert_eq!(m.stats.delivered, 1);
}

#[test]
fn seeded_loss_and_drift_are_repeatable() {
    let run = |seed| {
        let mut m = Mesh::new(9, 3, seed, 50);
        m.loss_per_mille = 220;
        for i in 1..=10 {
            m.send(0, 8, i);
            m.advance(u64::from(i) * 12000);
        }
        m.into_stats()
    };
    let a = run(17);
    assert!(a.lost > 0);
    assert_eq!(a, run(17));
    assert_ne!(a, run(42));
}

fn topology(m: &mut Mesh, edges: &str) {
    for n in &mut m.nodes {
        n.peers.clear()
    }
    for line in edges.lines() {
        let line = line.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        let mut ids = line
            .split_whitespace()
            .map(|x| x.parse::<i32>().expect("integer link column"));
        let (a, b) = (ids.next().unwrap() as usize, ids.next().unwrap() as usize);
        if let Some(power) = ids.next() {
            let air = m.air.as_mut().expect("RSSI columns require capture mode");
            let reverse = ids.next().unwrap_or(power);
            for (i, j, dbm) in [(a, b, power), (b, a, reverse)] {
                assert!((-160..=0).contains(&dbm));
                air.means.insert((i, j), f64::from(dbm));
            }
        }
        assert!(
            ids.next().is_none() && a != b && a < m.nodes.len() && b < m.nodes.len(),
            "invalid edge: {line}"
        );
        if !m.nodes[a].peers.contains(&b) {
            m.link(a, b)
        }
    }
}

#[test]
fn alternative_path_survives_a_power_cut() {
    let mut m = Mesh::new(4, 4, 0, 0);
    topology(&mut m, "0 1\n1 3\n0 2\n2 3\n");
    m.nodes[1].charge = IDLE_MW;
    m.advance(2);
    m.send(0, 3, 1);
    m.advance(7000);
    assert_eq!(m.stats.power_cuts, 1);
    assert_eq!(m.stats.delivered, 1);
}

fn percentile(samples: &[u64], percent: usize) -> String {
    if samples.is_empty() {
        return "null".into();
    }
    format!("{}", samples[(samples.len() * percent).div_ceil(100) - 1])
}

#[test]
#[ignore = "run via python3 tools/sim.py"]
fn report() {
    let args: Vec<u64> = env::var("MCRS_SIM")
        .unwrap()
        .split_whitespace()
        .map(|n| n.parse().unwrap())
        .collect();
    let [
        count,
        width,
        seconds,
        interval,
        loss,
        ppm,
        reset,
        seed,
        burst,
        initial,
        solar,
        src,
        dst,
        partition,
        spread,
        body,
        damage,
        duplicate,
    ]: [u64; 18] = args.try_into().unwrap();
    let count = count as usize;
    let deferred: Vec<usize> = env::var("MCRS_DEFER")
        .unwrap_or_default()
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect();
    let relays = env::var("MCRS_RELAYS").ok().map(|ids| {
        ids.split_whitespace()
            .map(|v| v.parse().unwrap())
            .collect::<Vec<usize>>()
    });
    use crate::app::congestion::Mode;
    let policy = env::var("MCRS_POLICY")
        .ok()
        .map(|s| Mode::parse(&s).unwrap());
    let secondary: Vec<usize> = env::var("MCRS_SECONDARY")
        .unwrap_or_default()
        .split_whitespace()
        .map(|s| s.parse().unwrap())
        .collect();
    let backups: Vec<usize> = env::var("MCRS_BACKUPS")
        .unwrap_or_default()
        .split_whitespace()
        .map(|s| s.parse().unwrap())
        .collect();
    let mut m = Mesh::configured(
        count,
        width as usize,
        seed,
        ppm as i64,
        &deferred,
        relays.as_deref(),
        |id| {
            if backups.contains(&id) {
                Some(Mode::Backup)
            } else if secondary.contains(&id) {
                Some(Mode::Redundant)
            } else {
                policy
            }
        },
    );
    m.audience = env::var("MCRS_AUDIENCE").as_deref() == Ok("1");
    m.trace = env::var("MCRS_TRACE").as_deref() == Ok("1");
    if let Ok(parameters) = env::var("MCRS_RF") {
        let values: Vec<i16> = parameters
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        let [noise, acquire, hold, shadow, fade, fec, ppm]: [i16; 7] = values.try_into().unwrap();
        let mut rf = air::Air::new(
            seed,
            count,
            super::test_radio(crate::app::config::AppConfig::generated_defaults([7; 32]).radio()),
        );
        rf.noise = noise;
        rf.acquire = acquire.into();
        rf.hold = hold.into();
        rf.shadow = shadow.into();
        rf.fade = fade.into();
        rf.fec = fec as u64;
        rf.ppm = ppm.into();
        if let Ok(extra) = env::var("MCRS_CHANNEL") {
            let [sense, slow, background, late]: [u64; 4] = extra
                .split_whitespace()
                .map(|v| v.parse().unwrap())
                .collect::<Vec<_>>()
                .try_into()
                .unwrap();
            rf.sense_symbols = sense;
            rf.slow_db = slow as f64;
            rf.background = background;
            rf.late_lock = late != 0;
        }
        for n in &m.nodes {
            n.port.noise.set(noise)
        }
        if let Some(path) = env::var_os("MCRS_EXTERNAL") {
            rf.load_external(&std::fs::read_to_string(path).unwrap());
        }
        m.air = Some(rf);
    }
    if let Some(path) = env::var_os("MCRS_EDGES") {
        topology(&mut m, &std::fs::read_to_string(path).unwrap())
    }
    m.solar_mw = solar;
    m.text_bytes = body as usize;
    m.damage = damage as u32;
    m.duplicate = duplicate as u32;
    m.loss_per_mille = loss as u32;
    for n in &mut m.nodes {
        n.charge = CAPACITY * initial / 100
    }
    if env::var_os("MCRS_INTERACTIVE").is_some() {
        drive(&mut m, seconds * 1000);
        return;
    }
    #[derive(Default)]
    struct Events {
        send: Vec<u64>,
        retry: Vec<u64>,
        repair: Vec<u64>,
        reset: bool,
        split: bool,
    }
    let mut events = BTreeMap::<u64, Events>::new();
    let end = seconds * 1000;
    let schedule = env::var("MCRS_SCHEDULE").unwrap_or_default();
    let window = env::var("MCRS_WINDOW")
        .ok()
        .map(|s| s.parse::<u64>().unwrap())
        .unwrap_or(interval * 1000);
    assert!((1..=interval * 1000).contains(&window));
    let retry = env::var("MCRS_RETRY").unwrap_or_default();
    if !retry.is_empty() {
        assert!(matches!(
            retry.as_str(),
            "echo" | "always" | "path" | "path3"
        ));
        assert!(m.audience && seconds == interval && src == 0 && burst * 2 <= count as u64);
    }
    let mut retry_seed = seed ^ 0x4cc8a3aa;
    let mut source_seed = seed ^ 0xae71c5506319;
    let mut repair_seed = seed ^ 0x420df3e2;
    for t in (0..end).step_by(interval as usize * 1000) {
        for i in 0..burst {
            let at = t + match schedule.as_str() {
                "random" => u64::from(random(&mut source_seed)) % window,
                "access" => 100 + i * interval * 1000 / burst,
                "slots" => i * interval * 1000 / burst,
                _ => i * spread / (burst - 1).max(1),
            };
            if at < end {
                events.entry(at).or_default().send.push(i);
                if !retry.is_empty() {
                    let delay = 8000 + u64::from(random(&mut retry_seed)) % 8001;
                    events.entry(at + delay).or_default().retry.push(i);
                    if retry == "path3" {
                        let delay = 18000 + u64::from(random(&mut repair_seed)) % 4001;
                        events.entry(at + delay).or_default().repair.push(i);
                    }
                }
            }
        }
    }
    if reset > 0 {
        for t in (reset * 1000..end).step_by(reset as usize * 1000) {
            events.entry(t).or_default().reset = true
        }
    }
    let heal = end * 2 / 3;
    if partition != 0 {
        events.entry(end / 3).or_default().split = true;
        events.entry(heal).or_default().split = true;
    }
    let lengths: Vec<usize> = env::var("MCRS_LENGTHS")
        .unwrap_or_default()
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect();
    let mut size_seed = seed ^ 0x74eaf5d8;
    let mut seq = 0;
    let mut faults = seed ^ 0x12345678;
    for (
        t,
        Events {
            send,
            retry: due,
            repair,
            reset: boot,
            split,
        },
    ) in events
    {
        m.advance(t);
        if split {
            m.partition((t < heal).then_some(count / 2))
        }
        if boot {
            let id = random(&mut faults) as usize % count;
            if m.nodes[id].task.is_some() {
                m.reset(id, false)
            }
        }
        for i in due.into_iter().chain(repair) {
            let (&original, probe) = m
                .probes
                .iter()
                .find(|(_, p)| p.source == i as usize)
                .unwrap();
            let needs_retry = if matches!(retry.as_str(), "path" | "path3") {
                let mut evidence = EchoEvidence::default();
                for p in m.probes.values().filter(|p| p.source == i as usize) {
                    evidence.merge(&p.path_evidence);
                }
                !evidence.distinct
            } else {
                !probe.echoed
            };
            if retry == "always" || needs_retry {
                seq += 1;
                println!("retry {seq} {original}");
                m.send(i as usize, (dst + i) as usize % count, seq);
            }
        }
        for i in send {
            seq += 1;
            if !lengths.is_empty() {
                m.text_bytes = lengths[random(&mut size_seed) as usize % lengths.len()];
            }
            m.send((src + i) as usize % count, (dst + i) as usize % count, seq);
        }
    }
    let drain = env::var("MCRS_DRAIN")
        .ok()
        .map(|s| s.parse::<u64>().unwrap())
        .unwrap_or(0);
    m.advance(end + drain);
    let suppressed: u64 = m.nodes.iter().map(|n| n.port.suppressed.get()).sum();
    let reserved: u64 = m.nodes.iter().map(|n| n.port.reserved.get()).sum();
    let mut recovery = String::from("null");
    if partition != 0
        && let Some(t) = m
            .probes
            .values()
            .filter(|p| p.start >= heal)
            .filter_map(|p| p.arrived)
            .min()
    {
        recovery = format!("{}", t - heal)
    }
    let boards=m.nodes.iter().enumerate().map(|(i,n)|format!(
        r#"{{"id":{i},"down_ms":{},"tx_ms":{},"spent_mwh":{:.3},"remaining_mwh":{:.3},"peers":{:?}}}"#,
        n.down_ms,n.tx_ms,n.spent as f64/HOUR as f64,n.charge as f64/HOUR as f64,n.peers
    )).collect::<Vec<_>>().join(",");
    let mut received = vec![0u64; count];
    let mut offered = vec![0u64; count];
    for item in m.probes.values() {
        offered[item.target] += 1;
        received[item.target] += u64::from(item.arrived.is_some());
    }
    let mut s = m.into_stats();
    s.latencies.sort_unstable();
    let c = &s.rf;
    println!(
        r#"MCRS_RF {{"weak":{},"offset":{},"preamble":{},"payload":{},"half_duplex":{},"captured":{},"corrected":{}}}"#,
        c.weak, c.offset, c.preamble, c.payload, c.half, c.captured, c.corrected
    );
    println!(
        r#"MCRS_REPORT {{"offered":{offered:?},"received":{received:?},"suppressed":{suppressed},"reserved":{reserved},"sent":{},"delivered":{},"delivery_pct":{:.3},"p50_ms":{},"p95_ms":{},"after_heal_ms":{},"tx":{},"collided_rx":{},"lost_rx":{},"duplicates":{},"errors":{},"broken_rx":{},"injected_copies":{},"source_drops":{},"peak_queue":{},"restarts":{},"power_cuts":{},"boards":[{}]}}"#,
        s.sent,
        s.delivered,
        100.0 * s.delivered as f64 / s.sent as f64,
        percentile(&s.latencies, 50),
        percentile(&s.latencies, 95),
        recovery,
        s.tx,
        s.collisions,
        s.lost,
        s.duplicates,
        s.errors,
        s.broken,
        s.copies,
        s.source_drops,
        s.peak_queue,
        s.resets,
        s.power_cuts,
        boards
    );
}

#[test]
fn stock_endpoints() {
    use crate::app::congestion::Mode;
    let dir = env::var_os("MCRS_CODEC_DIR").map(std::path::PathBuf::from);
    for kind in ["ack", "group"] {
        for width in 1..=3 {
            let mut frame = Packet::decode(&probe(42)).unwrap();
            if kind == "group" {
                let mut ciphertext = vec![0; 48];
                ciphertext[0] = 42;
                frame.payload = Payload::GroupText(mcrs_protocol::GroupEncryptedPayload {
                    channel_hash: 0,
                    mac: [0; 2],
                    ciphertext,
                });
            }
            frame.path = RoutePath::Normal(
                Path::new(mcrs_protocol::HashSize::new(width).unwrap(), Vec::new()).unwrap(),
            );
            let bytes = frame.encode().unwrap();
            if let Some(ref dir) = dir {
                assert_eq!(
                    std::fs::read(dir.join(format!("{kind}-{width}.in"))).unwrap(),
                    bytes
                );
            }
            let mut mesh = Mesh::configured(4, 4, 17, 0, &[], None, |i| {
                Some(match i {
                    1 => Mode::Adaptive,
                    2 => Mode::Redundant,
                    _ => Mode::Off,
                })
            });
            mesh.nodes[0].port.outbound.borrow_mut().push_back(bytes);
            mesh.nodes[0].port.due.set(0);
            mesh.advance(10000);
            let rx = mesh.nodes[3].port.first_probe.take().expect("two relays");
            let decoded = Packet::decode(&rx).unwrap();
            assert_eq!(decoded.payload, frame.payload);
            assert_eq!(decoded.normal_path().unwrap().hop_count(), 2);
            if let Some(ref dir) = dir {
                std::fs::write(dir.join(format!("{kind}-{width}.out")), rx).unwrap();
            }
        }
    }
}

#[test]
fn reordered_and_repeated_frames_keep_distinct_probes() {
    let mut mesh = Mesh::new(1, 1, 9, 0);
    for (index, id) in [3, 1, 3, 2, 2, 1].into_iter().enumerate() {
        inject(&mut mesh, 0, probe(id));
        mesh.advance((index as u64 + 1) * 2000);
    }
    assert_eq!(mesh.stats.tx, 3);
    assert_eq!(mesh.nodes[0].port.duplicates.get(), 3);
}

#[test]
fn broken_driver_length_is_rejected_without_losing_reception() {
    let mut m = Mesh::new(3, 3, 2, 0);
    inject(&mut m, 1, vec![0; mcrs_protocol::MAX_TRANS_UNIT + 1]);
    m.advance(2000);
    assert_eq!(m.nodes[1].port.errors.get(), 1);
    assert_eq!(m.stats.tx, 0);
    m.send(2, 0, 3);
    m.advance(9000);
    assert_eq!(m.stats.delivered, 1);
}

#[test]
fn malformed_and_replayed_input_are_counted_separately_from_delivery() {
    let mut mesh = Mesh::new(3, 3, 1, 0);
    mesh.text_bytes = 48;
    mesh.damage = 1000;
    mesh.send(0, 2, 1);
    mesh.advance(5000);
    assert_eq!(mesh.stats.delivered, 0);
    assert_eq!(mesh.nodes[1].port.errors.get(), 1);
    mesh.damage = 0;
    mesh.duplicate = 1000;
    mesh.send(2, 0, 2);
    mesh.advance(15000);
    let stats = mesh.into_stats();
    assert_eq!(stats.delivered, 1);
    assert_eq!(stats.broken, 1);
    assert!(stats.copies >= 2 && stats.duplicates > 0);
}

#[test]
fn equal_paths_need_asymmetric_delays() {
    fn crossing(defer: &[usize], outage: bool) -> u64 {
        let mut mesh = Mesh::with_roles(6, 6, 42, 0, defer, None);
        mesh.link(5, 0);
        mesh.text_bytes = 48;
        if outage {
            mesh.nodes[1].charge = IDLE_MW;
            mesh.advance(2);
        }
        mesh.send(0, 3, 1);
        mesh.advance(9000);
        mesh.stats.delivered
    }
    assert_eq!(crossing(&[], false), 0);
    assert_eq!(crossing(&[4, 5], false), 1);
    assert_eq!(crossing(&[4, 5], true), 1);
}

#[test]
fn endpoint_still_sends_but_does_not_relay() {
    let mut mesh = Mesh::with_roles(3, 3, 42, 0, &[], Some(&[0, 2]));
    mesh.send(0, 2, 1);
    mesh.advance(5000);
    assert_eq!(mesh.stats.delivered, 0);
    mesh.send(1, 2, 2);
    mesh.advance(9000);
    assert_eq!(mesh.stats.delivered, 1);
}

#[test]
fn asymmetric_link_levels_reach_the_driver_and_survive_reset() {
    let mut m = Mesh::new(2, 2, 1, 0);
    let mut rf = air::Air::new(
        1,
        2,
        crate::app::config::AppConfig::generated_defaults([7; 32]).radio(),
    );
    rf.fade = 0.;
    m.air = Some(rf);
    topology(&mut m, "0 1 -140 -80");
    m.send(0, 1, 1);
    m.advance(2000);
    assert_eq!(m.stats.rf.weak, 1);
    m.reset(0, false);
    m.send(1, 0, 2);
    m.advance(4000);
    assert_eq!(m.stats.delivered, 1);
    assert!(m.nodes[0].port.first_probe.borrow().is_some());
}

#[test]
fn capture_mesh_reproduces_and_clears_inflight_state() {
    fn run(seed: u64) -> Stats {
        let mut m = Mesh::new(6, 6, seed, 30);
        m.air = Some(air::Air::new(
            seed,
            6,
            super::test_radio(crate::app::config::AppConfig::generated_defaults([7; 32]).radio()),
        ));
        m.link(0, 5);
        m.text_bytes = 48;
        m.send(0, 3, 1);
        m.advance(100);
        m.partition(Some(3));
        m.reset(0, false);
        m.advance(1000);
        assert_eq!(m.stats.delivered, 0);
        m.partition(None);
        for seq in 2..12 {
            m.send(0, 3, seq);
            m.advance(m.time.get() + 9000);
        }
        m.into_stats()
    }
    assert_eq!(run(42), run(42));
    assert_ne!(run(42), run(15));
}

fn group_probe(seq: u8, hashes: &[u8]) -> Vec<u8> {
    Packet {
        route_type: RouteType::Flood,
        transport_codes: None,
        path: RoutePath::Normal(Path::new(mcrs_protocol::HashSize::One, hashes.to_vec()).unwrap()),
        payload: Payload::GroupText(mcrs_protocol::GroupEncryptedPayload {
            channel_hash: 0,
            mac: [0; 2],
            ciphertext: vec![seq; 16],
        }),
    }
    .encode()
    .unwrap()
}

#[test]
fn secondary_cancellation_requires_two_distinct_forwarders() {
    use crate::app::congestion::Mode;
    for mode in [Mode::Off, Mode::Adaptive, Mode::Redundant] {
        let mut m = Mesh::configured(1, 1, 7, 0, &[], None, |_| Some(mode));
        inject(&mut m, 0, group_probe(1, &[]));
        for _ in 0..3 {
            inject(&mut m, 0, group_probe(1, &[33]))
        }
        assert_eq!(m.nodes[0].port.suppressed.get(), 0);
        inject(&mut m, 0, group_probe(1, &[34]));
        inject(&mut m, 0, group_probe(1, &[]));
        m.advance(6000);
        assert_eq!(m.stats.tx, u64::from(mode != Mode::Redundant));
        assert_eq!(
            m.nodes[0].port.suppressed.get(),
            u64::from(mode == Mode::Redundant)
        );
        inject(&mut m, 0, group_probe(2, &[]));
        m.advance(12000);
        assert_eq!(m.stats.tx, 1 + u64::from(mode != Mode::Redundant));
    }
}
#[test]
fn adaptive_reserves_space_and_recovers() {
    use crate::app::congestion::Mode;
    let mut m = Mesh::configured(2, 2, 7, 0, &[], None, |_| Some(Mode::Adaptive));
    for i in 0..20 {
        inject(&mut m, 0, group_probe(i, &[]));
    }
    assert!(m.nodes[0].port.reserved.get() > 0);
    m.send(0, 1, 92);
    m.advance(30000);
    assert!(m.probes[&92].arrived.is_some());
    assert_eq!(m.nodes[0].port.drops.get(), 0);
    assert!(m.stats.peak_queue <= 16);
}
#[test]
fn returning_local_broadcast_stops_at_origin() {
    use crate::app::congestion::Mode;
    let mut m = Mesh::configured(2, 2, 7, 0, &[], None, |_| Some(Mode::Adaptive));
    m.text_bytes = 48;
    m.send(0, 1, 3);
    m.advance(9000);
    assert_eq!(m.stats.tx, 2);
    assert_eq!(m.nodes[0].port.duplicates.get(), 1);
}
#[test]
fn discovery_responses_are_bounded_and_recover() {
    use crate::app::{congestion::Mode, discovery};
    let mut m = Mesh::configured(1, 1, 7, 0, &[], None, |_| Some(Mode::Adaptive));
    for i in 0..10 {
        inject(
            &mut m,
            0,
            discovery::discover_neighbours_request(i).unwrap(),
        );
    }
    m.advance(20000);
    assert_eq!(m.stats.tx, 4);
    m.advance(121000);
    let before = m.stats.tx;
    inject(
        &mut m,
        0,
        discovery::discover_neighbours_request(12).unwrap(),
    );
    m.advance(140000);
    assert_eq!(m.stats.tx, before + 1);
}

#[test]
fn guard_staggers_startup_adverts_without_changing_the_count() {
    use crate::app::congestion::Mode;
    let mut m = Mesh::configured(8, 8, 3, 0, &[], None, |_| Some(Mode::Guard));
    for n in &mut m.nodes {
        n.peers.clear()
    }
    m.advance(30000);
    assert_eq!(m.stats.tx, 0);
    m.advance(38000);
    assert!(m.stats.tx > 0 && m.stats.tx < 8);
    m.advance(50000);
    assert_eq!(m.stats.tx, 8);
}

// Host-only, closed loop. Let the scheduler advance to each observation
// boundary before the Python application can react to arrivals.
fn drive(m: &mut Mesh, end: u64) {
    use std::io::{BufRead, Write};
    m.interactive = true;
    assert!(m.air.is_some());
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut words = line.split_whitespace();
        let until: u64 = words.next().unwrap().parse().unwrap();
        assert!(until > m.time.get() && until <= end);
        for word in words {
            let (node, item) = word.split_once('=').unwrap();
            let i: usize = node.parse().unwrap();
            if let Some(power) = item.strip_prefix('p') {
                let delta: i16 = power.parse().unwrap();
                assert!((-8..=0).contains(&delta));
                m.air.as_mut().unwrap().power_delta[i] = delta;
                continue;
            }
            assert!(item.is_ascii() && (42..=266).contains(&item.len()) && item.len() % 2 == 0);
            let bytes: Vec<_> = (0..item.len())
                .step_by(2)
                .map(|k| u8::from_str_radix(&item[k..k + 2], 16).unwrap())
                .collect();
            assert!(
                matches!(bytes[0], 0x15 | 0x16 | 0x19 | 0x1a)
                    && bytes[1] == 0
                    && Packet::decode(&bytes).is_ok()
            );
            assert!(env::var_os("STOCK").is_none() || !m.nodes[i].port.relay);
            let p = &m.nodes[i].port;
            p.outbound.borrow_mut().push_back(bytes);
            p.due.set(m.time.get());
        }
        m.advance(until);
        println!("STEP {until} {} {}", m.stats.tx, m.stats.errors);
        std::io::stdout().flush().unwrap();
        if until == end {
            return;
        }
    }
    panic!("incomplete simulation");
}
