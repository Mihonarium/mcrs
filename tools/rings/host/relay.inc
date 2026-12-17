    if port.relay && (std::env::var_os("STOCK").is_some()
        || (std::env::var_os("MCRS_ALT_STOCK").is_some() && port.id % 2 == 1)
        || (std::env::var_os("MIX").is_some() && !port.defer)) {
        #[link(name = "stock")]
        unsafe extern "C" {
            fn init_relay(seed: u32, key: *const u8) -> *mut core::ffi::c_void;
            fn step(node: *mut core::ffi::c_void, now: u64, times: *const u32, input: *const u8,
                    len: i32, out: *mut u8, busy: i32, q: *mut i32) -> i32;
        }
        // SAFETY: the host adapter copies the 32-byte key synchronously.
        let key: &[u8; 32] = config.identity().public_key();
        let node = unsafe { init_relay(board.random_u32(), key.as_ptr()) };
        let times: [u32; 257] = core::array::from_fn(|i| config.radio().packet_airtime_ms(i));
        loop {
            assert!(port.outbound.borrow().is_empty());
            port.listening.set(true);
            let (data, _, _) = port.rx.borrow_mut().pop_front().unwrap_or_default();
            assert!(data.len() <= 256);
            let mut bytes = [0u8; 256];
            let mut q = 0;
            // SAFETY: node is exclusive to this task for this one-process trial.
            // The adapter reads only len bytes, checks every airtime index and
            // writes at most 256 bytes. All buffer access ends before returning.
            let len = unsafe {
                step(node, board.now_millis(), times.as_ptr(), data.as_ptr(), data.len() as i32,
                     bytes.as_mut_ptr(), port.busy.get() as i32, &mut q)
            } as usize;
            port.queued.set(q as u16);
            if len > 0 {
                radio.transmit(&bytes[..len]).await.unwrap();
            } else if q > 0 || !port.rx.borrow().is_empty() {
                port.until(port.now.get() + 1).await;
            } else {
                radio.wait_for_irq().await.unwrap();
            }
        }
    }
