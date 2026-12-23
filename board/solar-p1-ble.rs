//! MCRS repeater for the SenseCAP Solar Node P1 with a restricted BLE companion
//! interface and the USB terminal.
#![no_std]
#![no_main]

extern crate alloc;

use defmt_rtt as _;
use embassy_nrf::{
    bind_interrupts,
    gpio::{Input, Level, Output, OutputDrive, Pull},
    interrupt::{self, InterruptExt, Priority},
    nvmc::Nvmc,
    peripherals,
    rng::Rng,
    spim::{self, Spim},
    usb::vbus_detect::SoftwareVbusDetect,
};
use embassy_time::Delay;
use embedded_alloc::LlffHeap as Heap;
use embedded_hal_bus::spi::ExclusiveDevice;
use mcrs_nrf::{
    HEAP_SIZE, NrfPlatform, NrfStorage,
    battery::{BatteryConfig, NrfBattery},
    sleep, usb_console,
};
use mcrs_repeater::{
    Repeater,
    app::config::AppConfig,
    platform::{
        LocalConsole, NoDisplay,
        led::{GpioLed, PinState},
        sensors::{SensorReadings, Sensors},
    },
};
use mcrs_sx1262::{BoardConfig, Sx1262, TcxoCtrlVoltage};
use panic_probe as _;

#[path = "../platform/nrf52840/src/ble.rs"]
mod ble;
#[cfg(feature = "ble-gps")]
#[path = "../platform/nrf52840/src/phone_gps.rs"]
mod gps;
#[cfg(feature = "ble-gps")]
bind_interrupts!(struct GpsIrqs { UARTE0 => embassy_nrf::uarte::InterruptHandler<peripherals::UARTE0>; });
struct NoTemp;
impl Sensors for NoTemp {
    async fn sample(&mut self, _: &mut SensorReadings) {}
}

const MODEL: &str = "SenseCAP Solar Node P1";

#[global_allocator]
static HEAP: Heap = Heap::empty();

bind_interrupts!(struct Irqs {
    USBD => embassy_nrf::usb::InterruptHandler<peripherals::USBD>;
    SAADC => embassy_nrf::saadc::InterruptHandler;
    TWISPI1 => spim::InterruptHandler<peripherals::TWISPI1>;
});

#[embassy_executor::main]
async fn main(_spawner: embassy_executor::Spawner) -> ! {
    unsafe {
        embedded_alloc::init!(HEAP, HEAP_SIZE);
    }

    let mut config = embassy_nrf::config::Config::default();
    config.lfclk_source = embassy_nrf::config::LfclkSource::ExternalXtal;
    // Solar P1 (XIAO nRF52840 Plus) has the external components for the VDD DC/DC converter.
    config.dcdc.reg1 = true;
    config.gpiote_interrupt_priority = Priority::P3;
    config.time_interrupt_priority = Priority::P3;
    let p = embassy_nrf::init(config);
    interrupt::SAADC.set_priority(Priority::P3);
    interrupt::TWISPI1.set_priority(Priority::P3);
    interrupt::USBD.set_priority(Priority::P3);
    // Keep GPS off unless enabled explicitly in a GPS-capable build.
    let _gps_enable = Output::new(p.P1_05, Level::Low, OutputDrive::Standard);

    let mut nss = Output::new(p.P0_04, Level::High, OutputDrive::Standard);
    let mut reset = Output::new(p.P0_28, Level::Low, OutputDrive::Standard);
    let mut rx_enable = Output::new(p.P0_05, Level::Low, OutputDrive::Standard);

    let mut battery = NrfBattery::new(
        p.SAADC,
        Irqs,
        p.P0_31,
        Some(Output::new(p.P0_14, Level::Low, OutputDrive::Standard)),
        BatteryConfig::xiao(),
    );
    let mut storage = NrfStorage::new(Nvmc::new(p.NVMC));
    let mut watchdog = sleep::check_startup_voltage(&mut battery, &mut storage, p.WDT).await;
    // Leave storage read-only. Never mount for writing or reformat on this build.
    reset.set_high();

    let mut usb_config = embassy_usb::Config::new(0x2886, 0x0059);
    usb_config.manufacturer = Some("Seeed Studio");
    usb_config.product = Some("MCRS SenseCAP Solar Node P1");
    let serial = alloc::format!(
        "{:08X}{:08X}",
        embassy_nrf::pac::FICR.deviceid(1).read(),
        embassy_nrf::pac::FICR.deviceid(0).read()
    );
    usb_config.serial_number = Some(&serial);
    let vbus = SoftwareVbusDetect::new(false, false);
    let mut usb_buffers = usb_console::UsbBuffers::new();
    let (mut usb, mut console) = if AppConfig::load_console_enabled(&mut storage) {
        usb_console::build_usb(
            embassy_nrf::usb::Driver::new(p.USBD, Irqs, &vbus),
            usb_config,
            &mut usb_buffers,
        )
    } else {
        (None, LocalConsole(None))
    };

    let dio1 = Input::new(p.P0_03, Pull::Down);
    let busy = Input::new(p.P0_29, Pull::None);

    let mut spi_config = spim::Config::default();
    spi_config.frequency = spim::Frequency::M2;
    let mut spim = Spim::new(p.TWISPI1, Irqs, p.P1_13, p.P1_14, p.P1_15, spi_config);
    let spi = ExclusiveDevice::new(&mut spim, &mut nss, Delay).unwrap();

    let mut radio = Sx1262::new(
        spi,
        &mut reset,
        dio1,
        busy,
        Some(&mut rx_enable),
        Delay,
        BoardConfig {
            tcxo_ctrl: Some(TcxoCtrlVoltage::Ctrl1V8),
            use_dcdc: true,
        },
    );
    let mut seed = [0; 32];
    {
        let mut rng = Rng::new_blocking(p.RNG);
        rng.set_bias_correction(true);
        rng.blocking_fill_bytes(&mut seed);
    }
    let (sd, server) = ble::enable();
    let platform = NrfPlatform::bluetooth(MODEL, seed, sd);

    let mut led = GpioLed::new(
        Output::new(p.P0_15, Level::Low, OutputDrive::Standard),
        PinState::High,
    )
    .unwrap();
    let mut display = NoDisplay;
    let mut button = Input::new(p.P1_07, Pull::Up);
    let mut sensors = NoTemp;
    let repeater = Repeater::new(
        platform,
        storage,
        &mut radio,
        &mut console,
        &mut display,
        &mut button,
        &mut battery,
        &mut sensors,
        &mut led,
    );
    let context = repeater.context();
    if !context
        .with_config(|c| {
            c.identity_label() == "storage"
                && c.radio().validate().is_ok()
                && !c.remote_cli_password().is_empty()
                && c.remote_cli_password() != "meshcore"
        })
        .await
    {
        loop {
            watchdog.pet();
            embassy_time::Timer::after_secs(1).await;
        }
    }
    let fresh = || async {
        let app = mcrs_repeater::app::companion::Companion::new(context).await;
        #[cfg(feature = "ble-room")]
        let app = {
            use mcrs_repeater::app::phone_admin::verifier;
            const SEED: [u8; 32] = verifier(env!("MCRS_ROOM_SEED"));
            const PASSWORD: [u8; 32] = verifier(env!("MCRS_ROOM_PASSWORD_SHA256"));
            let mut app = app;
            if !app.enable_room(SEED, PASSWORD) {
                defmt::warn!("Invalid room configuration. Room disabled.");
            }
            app
        };
        app
    };
    let app = fresh().await;
    #[cfg(feature = "ble-store")]
    if !ble::flash::init(sd, context, app, _spawner) {
        // A failed restore may have partially populated the unpublished object.
        defmt::warn!("Phone journal restore failed. Running without persistence.");
        context.phone.replace(Some(fresh().await));
    }
    #[cfg(not(feature = "ble-store"))]
    context.phone.replace(Some(app));
    #[cfg(feature = "ble-gps")]
    let background = {
        use embassy_nrf::uarte::{Baudrate, Config, UarteRx};
        interrupt::UARTE0.set_priority(Priority::P3);
        let mut cfg = Config::default();
        cfg.baudrate = Baudrate::Baud9600;
        let rx = UarteRx::new(p.UARTE0, GpsIrqs, p.P1_12, cfg);
        let en = _gps_enable;
        embassy_futures::join::join(ble::maintain(context), gps::run(context, rx, en))
    };
    #[cfg(not(feature = "ble-gps"))]
    let background = ble::maintain(context);
    let request = repeater
        .run(
            true,
            embassy_futures::join::join4(
                ble::drive(sd, &vbus),
                ble::run(sd, &server, context),
                background,
                async {
                    if let Some(usb) = &mut usb {
                        usb.run().await;
                    }
                },
            ),
            || watchdog.pet(),
        )
        .await;
    if let Some(usb) = &mut usb {
        usb.disable().await;
    }
    battery.shutdown();
    let asleep = sleep::shutdown_radio(&mut radio).await;
    drop(radio);
    rx_enable.set_low();
    drop(spim);
    if !asleep {
        reset.set_low();
    }
    // POWER/CLOCK belong to S140 until reset.
    if let mcrs_repeater::SleepRequest::Hibernate(duration) = request {
        sleep::sleep_for(
            embassy_time::Duration::from_secs(duration.as_secs()),
            Some(&mut watchdog),
        )
        .await;
    }
    // The normal startup voltage gate checks for recovery before enabling BLE.
    cortex_m::peripheral::SCB::sys_reset()
}
