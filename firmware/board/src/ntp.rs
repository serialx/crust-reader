//! SNTP client packet and era conversion shared with the loopback test.
//! The application is responsible for its own clock floor.
pub const POOL: &str = "pool.ntp.org";
pub const SECONDARY: &str = "time.nist.gov";
pub const PORT: u16 = 123;
pub const fn request() -> [u8; 48] {
    let mut packet = [0; 48];
    packet[0] = (4 << 3) | 3;
    packet
}
pub fn epoch(reply: &[u8]) -> Option<i64> {
    if reply.len() != 48 || reply[0] & 7 != 4 || reply[0] >> 6 == 3 || !(1..=15).contains(&reply[1])
    {
        return None;
    }
    let seconds = u32::from_be_bytes(reply[40..44].try_into().ok()?);
    // Like lwIP's SNTP epoch conversion, choose 1968..2104 across
    // the unsigned seconds wrap in February 2036.
    Some(i64::from(seconds as i32) + 2_085_978_496)
}
pub trait Datagram {
    fn exchange(
        &self,
        host: &str,
        port: u16,
        packet: &[u8],
        response: &mut [u8],
    ) -> impl Future<Output = Option<usize>>;
}
pub async fn sample(socket: &impl Datagram, host: &str) -> Option<i64> {
    let mut packet = [0; 49];
    let n = socket.exchange(host, PORT, &request(), &mut packet).await?;
    epoch(packet.get(..n)?)
}
