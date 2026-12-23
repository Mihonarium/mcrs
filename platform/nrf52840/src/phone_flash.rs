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
        store::{SIZE, fingerprint, valid},
    },
};
use nrf_softdevice::{Flash, Softdevice};

type Context = AppContext<mcrs_nrf::NrfPlatform, mcrs_nrf::NrfStorage>;
const BANK: [u32; 2] = [0xE5000, 0xE9000];
const _: () = assert!(BANK[0] + SIZE as u32 == BANK[1] && BANK[1] + SIZE as u32 == 0xED000);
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
    let mut seq = 0;
    let mut bank = 1;
    let mut blank = true;
    for (i, addr) in BANK.iter().enumerate() {
        if flash.read(*addr, &mut buf).is_err() {
            return false;
        }
        blank &= buf.iter().all(|b| *b == 255);
        if let Some((n, _)) = valid(&buf)
            && n > seq
        {
            seq = n;
            bank = i
        }
    }
    if !blank {
        if seq == 0 || flash.read(BANK[bank], &mut buf).is_err() {
            return false;
        }
        let Some(data) = app.restore(&buf) else {
            return false;
        };
        if !data.is_empty() {
            if data.len() != 27 {
                return false;
            }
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
    let previous = (!blank).then(|| fingerprint(&buf));
    drop(buf);
    ctx.phone.replace(Some(app));
    // A SoftDevice flash future must never be cancelled. Own it in a
    // dedicated task outside the cancellable radio and connection loops.
    spawner.spawn(save(ctx, flash, bank, seq, previous).unwrap());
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
) {
    loop {
        Timer::after_secs(120).await;
        let Some(next) = seq.checked_add(1) else {
            return;
        };
        let Some(data) = ctx
            .phone
            .borrow()
            .as_ref()
            .and_then(|a| a.snapshot(next, &bond()))
        else {
            continue;
        };
        let signature = fingerprint(&data);
        if previous == Some(signature) {
            continue;
        }
        if persist(&mut flash, BANK[1 - bank], &data).await {
            bank = 1 - bank;
            seq = next;
            previous = Some(signature);
        } else {
            defmt::warn!("BLE snapshot failed");
        }
    }
}
