"""Instrument only a temporary copy of the Rust test target."""

import sys
from pathlib import Path

root = Path(sys.argv[1]) / "repeater/src"
host = Path(__file__).resolve().parent
if root.resolve() == host.parents[2] / "repeater/src":
    raise RuntimeError("expected temporary directory")


def replace(file, old, new):
    path = root / file
    text = path.read_text()
    if text.count(old) != 1:
        raise ValueError(f"check instrumentation site {file} {old}")
    path.write_text(text.replace(old, new))


hook = "    let ctx = AppContext::new(board, config, flash);"
replace("repeater/sim/board.rs", hook, (host / "relay.inc").read_text() + hook)
replace(
    "repeater/sim/board.rs",
    "app::periodic::run(&ctx, &mut sensors),",
    "core::future::pending::<()>(),",
)
replace("repeater/sim/board.rs", "let mut sensors = Board(port.clone());", "")
replace(
    "repeater.rs",
    "periodic::startup_advert(context),",
    "core::future::pending::<()>(),",
)
replace(
    "app/mod.rs",
    "let stock = context.control.mode.get() == congestion::Mode::Stock;",
    'let stock = context.control.mode.get() == congestion::Mode::Stock && !ab("backoff");',
)
replace(
    "app/mod.rs",
    "if matches!(head.class, Class::Stock(_))",
    'if !ab("priority") && matches!(head.class, Class::Stock(_))',
)
replace(
    "app/mod.rs",
    "if config.congestion() == congestion::Mode::Stock {",
    'if config.congestion() == congestion::Mode::Stock && !ab("delay") {',
)
replace(
    "app/mod.rs",
    "if stock && until_ms > now {",
    'if stock && !ab("rx") && until_ms > now {',
)
with (root / "app/mod.rs").open("a") as f:
    f.write("""
fn ab(flag:&str)->bool {
    extern crate std;
    std::env::var("MCRS_AB").is_ok_and(|s|s.split('-').any(|v|v==flag))
}
""")
