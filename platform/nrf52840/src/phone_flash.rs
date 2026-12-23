//! Optional S140-mediated storage. Both banks live inside the application
//! allocation, never in the bootloader, S140 or repeater filesystem.
use super::{BOND, EncryptionInfo, MasterId};
use alloc::{vec, vec::Vec};
use embassy_time::Timer;
use embedded_storage::nor_flash::ReadNorFlash;
use embedded_storage_async::nor_flash::NorFlash;
use mcrs_repeater::app::{
    AppContext,
    companion::{
        Companion,
        store::{Banks, Pace, SIZE, fingerprint, valid},
    },
};
use nrf_softdevice::{Flash, Softdevice};

type Context = AppContext<mcrs_nrf::NrfPlatform, mcrs_nrf::NrfStorage>;
const BANK: [u32; 2] = [0xC4000, 0xCC000];
const _: () = assert!(BANK[0] + SIZE as u32 == BANK[1] && BANK[1] + SIZE as u32 == 0xD4000);
fn bond() -> Vec<u8> {
    let mut data = Vec::new();
    if let Some((id, key)) = critical_section::with(|cs| BOND.borrow(cs).get()) {
        data.extend(id.ediv.to_le_bytes());
        data.extend(id.rand);
        data.extend(key.ltk);
        data.push(key.flags)
    }
    data
}

pub fn init(
    sd: &'static Softdevice,
    ctx: &'static Context,
    mut app: Companion,
    spawner: embassy_executor::Spawner,
) -> bool {
    let mut flash = Flash::take(sd);
    let mut buf = vec![0; SIZE];
    let mut banks = Banks::default();
    for (i, addr) in BANK.iter().enumerate() {
        if flash.read(*addr, &mut buf).is_err() {
            banks.blocked = true;
            break;
        }
        banks.inspect(i, &buf);
    }
    let (seq, bank) = banks.newest.unwrap_or((0, 1));
    if banks.newest.is_some() {
        let restored = if flash.read(BANK[bank], &mut buf).is_ok()
            && valid(&buf).is_some_and(|(s, _)| s == seq)
        {
            app.restore(&buf).filter(|b| matches!(b.len(), 0 | 27))
        } else {
            None
        };
        let Some(data) = restored else { return false };
        if !data.is_empty() {
            let id = MasterId {
                ediv: u16::from_le_bytes([data[0], data[1]]),
                rand: data[2..10].try_into().unwrap(),
            };
            let key = EncryptionInfo {
                ltk: data[10..26].try_into().unwrap(),
                flags: data[26],
            };
            critical_section::with(|cs| BOND.borrow(cs).set(Some((id, key))));
        }
    }
    if banks.blocked {
        defmt::warn!("Unrecognized or unreadable phone flash. Persistence disabled.");
        ctx.phone.replace(Some(app));
        return true;
    }
    app.journal_enabled();
    let previous = banks.newest.map(|_| fingerprint(&buf));
    drop(buf);
    let important = app.important(&bond());
    let previous = previous.or_else(|| app.snapshot(1, &bond()).map(|d| fingerprint(&d)));
    ctx.phone.replace(Some(app));
    spawner.spawn(save(ctx, flash, bank, seq, previous, important).unwrap());
    true
}
#[repr(align(4))]
struct Aligned([u8; 256]);
async fn persist(flash: &mut Flash, addr: u32, data: &[u8]) -> bool {
    if !BANK.contains(&addr) || data.len() != SIZE {
        return false;
    }
    if flash.erase(addr, addr + SIZE as u32).await.is_err() {
        return false;
    }
    let mut buf = Aligned([0; 256]);
    for (i, chunk) in data[..SIZE - 4].chunks(256).enumerate() {
        buf.0[..chunk.len()].copy_from_slice(chunk);
        let offset = addr + (i * 256) as u32;
        if flash.write(offset, &buf.0[..chunk.len()]).await.is_err()
            || flash.read(offset, &mut buf.0[..chunk.len()]).is_err()
            || &buf.0[..chunk.len()] != chunk
        {
            return false;
        }
    }
    let last = addr + SIZE as u32 - 4;
    buf.0[..4].copy_from_slice(b"DONE");
    flash.write(last, &buf.0[..4]).await.is_ok()
        && flash.read(last, &mut buf.0[..4]).is_ok()
        && &buf.0[..4] == b"DONE"
}

#[embassy_executor::task]
async fn save(
    ctx: &'static Context,
    mut flash: Flash,
    mut bank: usize,
    mut seq: u32,
    mut previous: Option<[u8; 32]>,
    mut important: [u8; 32],
) {
    let mut pace = Pace::new();
    let mut slow_check = 21600;
    let mut retry = 0;
    let start = embassy_time::Instant::now();
    loop {
        Timer::after_secs(30).await;
        let seconds = start.elapsed().as_secs();
        let bond = bond();
        let Some(now) = ctx.phone.borrow().as_ref().map(|a| a.important(&bond)) else {
            continue;
        };
        let urgent = now != important;
        if seconds < retry || (!urgent && seconds < slow_check) {
            continue;
        }
        if !urgent {
            slow_check = seconds + 1800;
        }
        let Some(next) = seq.checked_add(1) else {
            return;
        };
        let Some(data) = ctx
            .phone
            .borrow()
            .as_ref()
            .and_then(|a| a.snapshot(next, &bond))
        else {
            continue;
        };
        let signature = fingerprint(&data);
        if previous == Some(signature) {
            continue;
        }
        if !pace.attempt(seconds, urgent) {
            retry = seconds + 300;
            continue;
        }
        if persist(&mut flash, BANK[1 - bank], &data).await {
            bank = 1 - bank;
            seq = next;
            previous = Some(signature);
            important = now;
            pace.committed(seconds);
            slow_check = seconds + 21600;
        } else {
            retry = seconds + 300;
            defmt::warn!("BLE snapshot failed");
        }
    }
}
