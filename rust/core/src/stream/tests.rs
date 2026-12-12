use super::*;

#[test]
fn failed_requests_preserve_order_and_ownership() {
    let sizes = [(16, 2), (16, 2), (32, 2), (16, 4)];
    for fail in 0..=4 {
        let mut calls = 0;
        let buffers = acquire(sizes, |count, size| {
            let id = calls;
            assert_eq!(sizes[id], (count, size));
            calls += 1;
            (id != fail).then_some(id)
        });
        assert_eq!(calls, 4);
        let mut expected = (0..4).rev().filter(|&id| id != fail);
        release_all(buffers, |id| assert_eq!(expected.next(), Some(id)));
        assert_eq!(expected.next(), None);
    }
}

#[test]
fn chunking_and_finalization() {
    struct Simulated {
        calls: usize,
        ended: bool,
    }
    impl Session<usize> for Simulated {
        fn start(&mut self, _: Codec) -> i32 {
            OK
        }
        fn step(
            &mut self,
            _: Direction,
            input: usize,
            output: usize,
            available: &mut Available,
            flush: i32,
        ) -> i32 {
            assert_eq!(
                (input, output),
                (self.calls * u32::MAX as usize, self.calls)
            );
            self.calls += 1;
            if self.calls == 1 {
                assert_eq!(available.input, u32::MAX);
                assert_eq!(flush, 0);
                available.input = 0;
                available.output -= 1;
                OK
            } else {
                assert_eq!(
                    *available,
                    Available {
                        input: 7,
                        output: 2
                    }
                );
                assert_eq!(flush, 4);
                available.input = 0;
                END
            }
        }
        fn end(&mut self, _: Direction) {
            assert!(!self.ended);
            self.ended = true;
        }
    }
    let Some(len) = (u32::MAX as usize).checked_add(7) else {
        return;
    };
    let mut session = Simulated {
        calls: 0,
        ended: false,
    };
    let result = Codec::Encode {
        level: 6,
        bits: 15,
        strategy: 0,
    }
    .run(&mut session, len, 3)
    .unwrap();
    assert_eq!((result.status, result.read, result.written), (OK, len, 1));
    assert!(session.ended);
}

#[test]
fn rollback_only_after_attaching_a_record() {
    let mut released = false;
    let status = create(
        71,
        |n, size| {
            assert_eq!((n, size), (1, 71));
            Some(42)
        },
        |_| STREAM_ERROR,
        |p| {
            assert_eq!(p, 42);
            released = true;
        },
    );
    assert_eq!(status, STREAM_ERROR);
    assert!(released);
    assert_eq!(
        create(
            71,
            |_, _| None::<u8>,
            |_| unreachable!(),
            |_| unreachable!()
        ),
        MEM_ERROR
    );
}
