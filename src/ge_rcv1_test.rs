#![no_std]
#![no_main]

use esp_backtrace as _;
use esp_hal::{
    clock::ClockControl,
    gpio::{Input, Output, PullDown},
    peripherals::Peripherals,
    prelude::*,
    timer::TimerGroup,
    Rtc,
};
use esp_println::println;

#[entry]
fn main() -> ! {
    let peripherals = Peripherals::take();
    let mut system = peripherals.SYSTEM.split();
    let clocks = ClockControl::boot_defaults(system.clock_control).freeze();

    let mut rtc = Rtc::new(peripherals.RTC_CNTL);
    let timer_group0 = TimerGroup::new(peripherals.TIMG0, &clocks);
    let mut wdt0 = timer_group0.wdt;
    wdt0.disable();
    let mut wdt1 = TimerGroup::new(peripherals.TIMG1, &clocks).wdt;
    wdt1.disable();
    rtc.swd.disable();
    rtc.rwdt.disable();

    let io = esp_hal::gpio::IO::new(peripherals.GPIO, peripherals.IO_MUX);

    // Entradas GE-RCV1
    let mut ch1: Input<PullDown> = io.pins.gpio13.into_pull_down_input();
    let mut ch2: Input<PullDown> = io.pins.gpio12.into_pull_down_input();
    let mut ch3: Input<PullDown> = io.pins.gpio14.into_pull_down_input();
    let mut ch4: Input<PullDown> = io.pins.gpio27.into_pull_down_input();

    // Salidas a relés
    // Ajusta estos GPIO a tus relés reales en la placa
    let mut r1: Output = io.pins.gpio16.into_push_pull_output();
    let mut r2: Output = io.pins.gpio17.into_push_pull_output();
    let mut r3: Output = io.pins.gpio18.into_push_pull_output();
    let mut r4: Output = io.pins.gpio19.into_push_pull_output();

    // Estados anteriores para detectar flancos de subida
    let mut last1 = ch1.is_high();
    let mut last2 = ch2.is_high();
    let mut last3 = ch3.is_high();
    let mut last4 = ch4.is_high();

    println!("GE-RCV1 listo, esperando botones...");

    loop {
        let now1 = ch1.is_high();
        let now2 = ch2.is_high();
        let now3 = ch3.is_high();
        let now4 = ch4.is_high();

        // CH1 -> Relé 1
        if now1 && !last1 {
            println!("GE-RCV1: Botón CH1 -> toggle R1");
            toggle_relay(&mut r1, 1);
        }

        // CH2 -> Relé 2
        if now2 && !last2 {
            println!("GE-RCV1: Botón CH2 -> toggle R2");
            toggle_relay(&mut r2, 2);
        }

        // CH3 -> Relé 3
        if now3 && !last3 {
            println!("GE-RCV1: Botón CH3 -> toggle R3");
            toggle_relay(&mut r3, 3);
        }

        // CH4 -> Relé 4
        if now4 && !last4 {
            println!("GE-RCV1: Botón CH4 -> toggle R4");
            toggle_relay(&mut r4, 4);
        }

        last1 = now1;
        last2 = now2;
        last3 = now3;
        last4 = now4;
    }
}

fn toggle_relay(pin: &mut Output, id: u8) {
    use esp_hal::gpio::Level;

    let current = pin.is_set_high();
    if current {
        pin.set_low();
        println!("Relé {} -> OFF", id);
    } else {
        pin.set_high();
        println!("Relé {} -> ON", id);
    }
}
