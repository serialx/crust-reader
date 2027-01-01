use crust_drivers::{
    card::{CREATE, Card, EXCLUSIVE, WRITE},
    sd::{Error, testing::RamCard},
};
use embassy_futures::block_on;

// A small superfloppy with two FATs, an empty root, one sector per cluster
// and no optional FSInfo sector. Data sectors start at sector 48.
fn blank() -> RamCard {
    let mut disk = vec![0; 512 * 512];
    disk[..3].copy_from_slice(&[0xeb, 0x58, 0x90]);
    disk[11..17].copy_from_slice(&[0, 2, 1, 32, 0, 2]);
    disk[21] = 0xf8;
    disk[32..36].copy_from_slice(&512u32.to_le_bytes());
    disk[36] = 8;
    disk[44] = 2;
    disk[82..90].copy_from_slice(b"FAT32   ");
    disk[510..512].copy_from_slice(&[0x55, 0xaa]);
    for sector in [32, 40] {
        let start = sector * 512;
        for (i, v) in [0x0fff_fff8u32, 0x0fff_ffff, 0x0fff_ffff]
            .into_iter()
            .enumerate()
        {
            disk[start + i * 4..start + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    RamCard::new(disk)
}

#[test]
fn cursors_and_file_errors() {
    block_on(async {
        let mut card = Card::mount(blank()).await.unwrap();
        assert_eq!(card.open("/gone", 0).await, Err(Error::NotFound));
        let file = card.open("/story.txt", CREATE | WRITE).await.unwrap();
        assert_eq!(
            card.open("/story.txt", CREATE | WRITE | EXCLUSIVE).await,
            Err(Error::AlreadyExists)
        );
        let bytes = vec![77; 1537];
        assert_eq!(card.write(file, &bytes).await.unwrap(), bytes.len());
        card.close(file).await.unwrap();
        assert!(card.read(file, &mut [0; 1]).await.is_err());
        let dir = card.open("/", 0).await.unwrap();
        let item = card.next(dir).await.unwrap();
        assert_eq!(card.size(item), 1537);
        assert!(card.write(item, &[1]).await.is_err());
        card.seek(item, 1536).await.unwrap();
        let mut out = [0; 2];
        assert_eq!(card.read(item, &mut out).await.unwrap(), 1);
        assert_eq!(out, [77, 0]);
        assert_eq!(card.next(dir).await.unwrap(), 0);
        card.seek(dir, 0).await.unwrap();
        assert_ne!(card.next(dir).await.unwrap(), 0);
    });
}

#[test]
fn replace_recovers_a_backup_and_preserves_siblings() {
    block_on(async {
        let mut card = Card::mount(blank()).await.unwrap();
        card.mkdir("/books/été", true).await.unwrap();
        let name = "/books/été/position.bin";
        card.atomic(name, b"first").await.unwrap();
        card.rename(name, "/books/été/position.bin.bak")
            .await
            .unwrap();
        card.atomic("/books/catalog", b"known").await.unwrap();
        card.atomic(name, b"second").await.unwrap();
        assert!(!card.exists("/books/été/position.bin.bak").await);
        assert!(!card.exists("/books/été/position.bin.tmp").await);
        assert!(card.remove("/books", true).await.is_err());
        let file = card.open(name, 0).await.unwrap();
        let mut out = [0; 6];
        assert_eq!(card.read(file, &mut out).await.unwrap(), 6);
        assert_eq!(&out, b"second");
        assert!(card.exists("/books/catalog").await);
    });
}
