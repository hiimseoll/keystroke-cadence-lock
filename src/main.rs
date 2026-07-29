
/*
   Author: hiimseoll
   Date: 2026.07.27.

*/

#![no_std]
#![no_main]

mod auth;
mod buzzer;
mod keypad;
mod model;
mod types;
mod wifi;
mod oled;
mod led;

use cyw43::aligned_bytes;
use cyw43_pio::{DEFAULT_CLOCK_DIVIDER, PioSpi};
use embassy_executor::Spawner;
use embassy_net::{Config as NetConfig, StackResources};
use embassy_rp::clocks::RoscRng;
use embassy_rp::gpio::{Input, Level, Output, Pull};
use embassy_rp::peripherals::{DMA_CH0, DMA_CH1, PIO0};
use embassy_rp::pio::{InterruptHandler as PioInterruptHandler, Pio};
use embassy_rp::pwm::{Config as PwmConfig, Pwm};
use embassy_rp::uart::{Config as UartConfig, UartTx};
use embassy_rp::{bind_interrupts, dma};
use embassy_sync::mutex::Mutex;
use embassy_time::{Duration, Instant, Timer};
use heapless::Vec;
use static_cell::StaticCell;
use {defmt_rtt as _, panic_probe as _};
use core::sync::atomic::Ordering;
use embassy_rp::i2c::{Config as I2cConfig, I2c};
use ssd1306::I2CDisplayInterface;

use auth::handle_submit;
use keypad::{handle_key, scan_matrix};
use types::{
    AuthMode, LockoutState, SharedControl, ACTIVE_POLL_INTERVAL, DEBOUNCE_MS, IDLE_POLL_INTERVAL,
    MAX_DIGITS, WIFI_CONNECTED,
};
use wifi::{cyw43_task, net_task, wifi_task};

bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => PioInterruptHandler<PIO0>;
    DMA_IRQ_0 => dma::InterruptHandler<DMA_CH0>, dma::InterruptHandler<DMA_CH1>;
});

#[defmt::panic_handler]
fn panic() -> ! {
    panic_probe::hard_fault();
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    // 인증 모드 선택: GND가 공통(pole)인 3핀 스위치.
    // GND-GP1 연결 = DuressDetectMode, GND-GP2 연결 = StrictAuthMode.
    // 둘 다 안 물린 애매한 경우는 안전한 쪽인 DuressDetectMode를 기본값으로 둔다.
    // 부팅 시 1회만 읽고 재부팅 전까지 바뀌지 않는다.
    let auth_mode = {
        let duress_pin = Input::new(p.PIN_1, Pull::Up);
        let strict_pin = Input::new(p.PIN_2, Pull::Up);
        let strict_low = strict_pin.is_low();
        defmt::info!(
            "auth mode pins: duress_pin_low={}, strict_pin_low={}",
            duress_pin.is_low(),
            strict_low
        );
        if strict_low {
            AuthMode::StrictAuthMode
        } else {
            AuthMode::DuressDetectMode
        }
    };

    let fw = aligned_bytes!("../cyw43-firmware/43439A0.bin");
    let clm = aligned_bytes!("../cyw43-firmware/43439A0_clm.bin");
    let nvram = aligned_bytes!("../cyw43-firmware/nvram_rp2040.bin");

    let pwr = Output::new(p.PIN_23, Level::Low);
    let cs = Output::new(p.PIN_25, Level::High);
    let mut pio = Pio::new(p.PIO0, Irqs);
    let spi = PioSpi::new(
        &mut pio.common,
        pio.sm0,
        DEFAULT_CLOCK_DIVIDER,
        pio.irq0,
        cs,
        p.PIN_24,
        p.PIN_29,
        dma::Channel::new(p.DMA_CH0, Irqs),
        dma::Channel::new(p.DMA_CH1, Irqs),
    );

    static STATE: StaticCell<cyw43::State> = StaticCell::new();
    let state = STATE.init(cyw43::State::new());
    let (net_device, mut control, runner) = cyw43::new(state, pwr, spi, fw, nvram).await;
    spawner.spawn(cyw43_task(runner).unwrap());

    control.init(clm).await;
    control
        .set_power_management(cyw43::PowerManagementMode::PowerSave)
        .await;

    // --- 네트워크 스택 (DHCP) ---
    let mut rng = RoscRng;
    let net_config = NetConfig::dhcpv4(Default::default());
    let seed = rng.next_u64();
    static RESOURCES: StaticCell<StackResources<5>> = StaticCell::new();
    let (stack, net_runner) = embassy_net::new(net_device, net_config, RESOURCES.init(StackResources::new()), seed);
    spawner.spawn(net_task(net_runner).unwrap());

    // --- WiFi: Control을 Mutex로 감싸서 메인 루프(LED)와 wifi_task(join)가 공유 ---
    static CONTROL: StaticCell<SharedControl> = StaticCell::new();
    let control: &'static SharedControl = CONTROL.init(Mutex::new(control));
    spawner.spawn(wifi_task(control, stack).unwrap());

    let mut uart_tx = UartTx::new_blocking(p.UART0, p.PIN_0, UartConfig::default());

    // --- 부저 (GP28 = PWM_SLICE6 채널A) ---
    let mut buzzer = Pwm::new_output_a(p.PWM_SLICE6, p.PIN_28, PwmConfig::default());

    // --- OLED (SPI0: CLK=GP6, MOSI=GP7, CS=GP5, DC=GP8, RST=GP9) ---
    let mut oled_rst = Output::new(p.PIN_9, Level::Low);
    Timer::after(Duration::from_millis(10)).await;
    oled_rst.set_high();
    Timer::after(Duration::from_millis(10)).await;

    // --- OLED (I2C1: SDA=GP10, SCL=GP11 / GP12=VCC 점프, GP13=GND 점프, 둘 다 Input으로 절대 미구동) ---
    let _oled_vcc_pin = Input::new(p.PIN_12, Pull::None);
    let _oled_gnd_pin = Input::new(p.PIN_13, Pull::None);
    let i2c = I2c::new_blocking(p.I2C1, p.PIN_11, p.PIN_10, {
        let mut cfg = I2cConfig::default();
        cfg.frequency = 400_000;
        cfg
    });
    let oled_interface = I2CDisplayInterface::new(i2c);
    let mut display = oled::init_display(oled_interface).unwrap();
    let mut lockout = LockoutState::new();
    let mut last_wifi_shown = false;
    let _ = oled::render_screen(&mut display, "READY", "retry left", lockout.retries_left, false, 0);

    // --- 키패드 ---
    let mut row_pins = [
        Output::new(p.PIN_20, Level::Low),
        Output::new(p.PIN_21, Level::Low),
        Output::new(p.PIN_22, Level::Low),
        Output::new(p.PIN_26, Level::Low),
    ];
    let col_pins = [
        Input::new(p.PIN_19, Pull::Down),
        Input::new(p.PIN_18, Pull::Down),
        Input::new(p.PIN_17, Pull::Down),
        Input::new(p.PIN_16, Pull::Down),
    ];

    let mut press_ts: Vec<u64, MAX_DIGITS> = Vec::new();
    let mut release_ts: Vec<u64, MAX_DIGITS> = Vec::new();
    let mut digits: Vec<u8, MAX_DIGITS> = Vec::new();

    let mut last_key: Option<char> = None;
    let mut candidate_key: Option<char> = None;
    let mut candidate_since: u64 = 0;
    let mut recording = false;

    loop {
        let scanned = scan_matrix(&mut row_pins, &col_pins).await;
        let now = Instant::now().as_millis();

        match scanned {
            Some(k) if candidate_key == Some(k) => {
                if last_key != Some(k) && now.wrapping_sub(candidate_since) >= DEBOUNCE_MS {
                    last_key = Some(k);
                    handle_key(
                        k,
                        candidate_since,
                        &mut recording,
                        &mut press_ts,
                        &mut digits,
                        control,
                        &mut uart_tx,
                        &mut display,
                        &lockout,
                    )
                        .await;
                }
            }
            Some(k) => {
                candidate_key = Some(k);
                candidate_since = now;
            }
            None => {
                if let Some(k) = last_key {
                    if recording && k.is_ascii_digit() && !release_ts.is_full() {
                        let _ = release_ts.push(now);
                    }
                    if k == '#' && recording {
                        handle_submit(
                            &mut press_ts,
                            &mut release_ts,
                            &mut digits,
                            &mut uart_tx,
                            control,
                            &mut buzzer,
                            stack,
                            &mut display,
                            &mut lockout,
                            auth_mode,
                        )
                            .await;
                        recording = false;
                    }
                }
                last_key = None;
                candidate_key = None;
            }
        }

        if !recording {
            let wifi_now = WIFI_CONNECTED.load(Ordering::Relaxed);
            if wifi_now != last_wifi_shown {
                last_wifi_shown = wifi_now;
                let _ = oled::render_screen(&mut display, "READY", "retry left", lockout.retries_left, wifi_now, 0);
            }
        }

        let poll_interval = if recording {
            ACTIVE_POLL_INTERVAL
        }
        else { // ready 상태에서 scan 주기 늦춤 -> 전력 소모 줄이기
            IDLE_POLL_INTERVAL
        };
        Timer::after(poll_interval).await;
    }
}