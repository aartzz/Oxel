use zbus::{
    message::Header,
    zvariant::{
        LE,
        serialized::{Context, Data},
    },
};

#[test]
fn ignore_extensions_and_preserve_known_flags_and_reply_serial() {
    // Little-endian method return with an extension followed by REPLY_SERIAL.
    for field in [10, 42, 255] {
        let bytes = [
            b'l', 2, 0x81, 1, 0, 0, 0, 0, 1, 0, 0, 0, 16, 0, 0, 0, field, 1, b'u', 0, 9, 0, 0, 0, 5, 1, b'u', 0, 7, 0,
            0, 0,
        ];
        let data = Data::new(&bytes[..], Context::new_dbus(LE, 0));
        let (header, size): (Header<'_>, _) = data.deserialize().unwrap();
        assert_eq!(size, bytes.len());
        assert_eq!(header.primary().flags().bits(), 1);
        assert_eq!(header.reply_serial().unwrap().get(), 7);
    }
}
