use canopus_bluetooth_audio_core::audio_input::*;

#[test]
fn the_ring_wraps_and_never_overwrites() {
    let ring = InputRing::<8>::new();
    assert_eq!(ring.write(&[1, 2, 3, 4, 5, 6]), 6);
    let mut out = [0; 8];
    assert_eq!(ring.read(&mut out[..4]), 4);
    assert_eq!(out[..4], [1, 2, 3, 4]);
    // Six free places, two of them behind the end.
    assert_eq!(ring.write(&[7, 8, 9, 10, 11, 12, 13]), 6);
    assert_eq!((ring.used(), ring.free()), (8, 0));
    assert_eq!(ring.write(&[99]), 0);
    assert_eq!(ring.read(&mut out), 8);
    assert_eq!(out, [5, 6, 7, 8, 9, 10, 11, 12]);
    assert_eq!(ring.read(&mut out), 0);
}

#[test]
fn a_song_goes_from_open_to_its_end() {
    let input = AudioInput::<16>::new();
    assert_eq!(input.write(&[1]), Err(InputError::Pipe));
    assert_eq!(input.start(), Err(InputError::Invalid));
    input.open().unwrap();
    assert_eq!(input.open(), Err(InputError::Busy));
    assert_eq!(input.write(&[1; 12]), Ok(12));
    assert_eq!(input.write(&[2; 12]), Ok(4));
    assert_eq!(input.write(&[3]), Err(InputError::Again));
    assert_eq!(input.drain(), Err(InputError::Invalid));
    input.start().unwrap();
    let song = input.generation();
    input.mark_playing(song);
    assert_eq!(input.state(), STATE_PLAYING);
    input.mark_underrun(song);
    assert_eq!(input.state(), STATE_BUFFERING);
    input.drain().unwrap();
    assert_eq!(input.write(&[4]), Err(InputError::Pipe));
    // The rest still plays; that does not change that it is the rest.
    input.mark_playing(song);
    input.mark_drained(song);
    assert_eq!(input.state(), STATE_DRAINING);
    let mut out = [0; 16];
    assert_eq!(input.consume(&mut out), 16);
    input.mark_drained(song);
    assert_eq!(input.state(), STATE_STOPPED);
    input.close();
    assert_eq!((input.state(), input.ring.used()), (STATE_CLOSED, 0));
}

#[test]
fn what_belongs_to_an_earlier_song_changes_nothing() {
    let input = AudioInput::<16>::new();
    input.open().unwrap();
    input.start().unwrap();
    let old = input.generation();
    input.close();
    input.open().unwrap();
    input.start().unwrap();
    let state = input.state();
    input.mark_playing(old);
    input.mark_underrun(old);
    input.mark_drained(old);
    input.fail(old);
    assert_eq!(input.state(), state);
    input.fail(input.generation());
    assert_eq!(input.state(), STATE_ERROR);
    assert_eq!(input.write(&[1]), Err(InputError::Io));
}

#[test]
fn it_can_be_made_in_place() {
    let mut place = core::mem::MaybeUninit::<AudioInput<16>>::uninit();
    // SAFETY: fresh memory of the right size.
    let input = unsafe {
        place
            .as_mut_ptr()
            .cast::<u8>()
            .write_bytes(0xa5, size_of::<AudioInput<16>>());
        AudioInput::initialize_at(place.as_mut_ptr());
        place.assume_init_ref()
    };
    assert_eq!((input.state(), input.ring.used()), (STATE_CLOSED, 0));
    assert_eq!(input.generation(), AudioInput::<16>::new().generation());
    input.open().unwrap();
}
