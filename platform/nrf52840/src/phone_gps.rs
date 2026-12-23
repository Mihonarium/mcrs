//! Optional SenseCAP Solar wiring from the pinned stock variant.
//! Keep GPS powered down until explicitly enabled.
use embassy_nrf::{gpio::Output, uarte::UarteRx};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use mcrs_repeater::{
    app::AppContext,
    platform::{Platform, Storage},
};
pub async fn run<P: Platform, S: Storage>(
    ctx: &AppContext<P, S>,
    mut rx: UarteRx<'_>,
    mut enable: Output<'_>,
) {
    let mut next = Instant::now();
    let mut buf = [0u8; 100];
    let mut count = 0;
    let mut previous = None;
    loop {
        let config = ctx.phone.borrow().as_ref().unwrap().gps_config();
        if previous != Some(config) {
            next = Instant::now();
            previous = Some(config);
            count = 0
        }
        if !config.0 || Instant::now() < next {
            enable.set_low();
            Timer::after_millis(500).await;
            continue;
        }
        enable.set_high();
        let mut block = [0; 32];
        if !matches!(
            with_timeout(Duration::from_secs(1), rx.read(&mut block)).await,
            Ok(Ok(()))
        ) {
            count = 0;
            continue;
        }
        for b in block {
            if b == b'$' {
                count = 0
            }
            if b == b'\n' {
                let valid = ctx
                    .phone
                    .borrow_mut()
                    .as_mut()
                    .unwrap()
                    .gps_sentence(&buf[..count]);
                count = 0;
                if valid && config.1 > 0 {
                    next = Instant::now() + Duration::from_secs(config.1 as u64);
                    break;
                }
            } else if count < buf.len() {
                buf[count] = b;
                count += 1
            }
        }
    }
}
