//! Preserve the directory order when several entries have one long name.
//! All allocation, directory changes and writes still go through Volume.
use super::{BlockWrite, Card, Error, File, Result, string};

impl<D: BlockWrite> Card<D> {
    async fn copy(&mut self, source: &str, mut dest: File) -> Result<(), D::Error> {
        let mut file = self.volume.open_file(source).await?;
        let mut block = [0; 512];
        while file.position() < file.size() {
            let n = self.volume.read_file(&mut file, &mut block).await?;
            if n == 0 {
                return Err(Error::InvalidOperation);
            }
            if self.volume.write_file(&mut dest, &block[..n]).await? != n {
                self.volume.flush_file(&mut dest).await?;
                return Err(Error::NoSpace);
            }
        }
        if dest.size() > file.size() {
            self.volume.set_len(&mut dest, file.size()).await?;
        }
        self.volume.flush_file(&mut dest).await?;
        self.volume.copy_times(&file, &dest).await?;
        self.volume.sync().await
    }

    pub(super) async fn restore_first(&mut self, backup: &str, path: &str) -> Result<(), D::Error> {
        let first = self.volume.open_file(path).await?;
        self.copy(backup, first).await?;
        self.remove(backup, false).await
    }

    pub(super) async fn replace_first(
        &mut self,
        temp: &str,
        path: &str,
        backup: &str,
    ) -> Result<(), D::Error> {
        // The original slot must remain occupied throughout. Use the usual
        // staged .tmp sibling for the backup itself, so an incomplete copy
        // is never mistaken for a complete rollback file.
        let pending = string(&[backup, ".tmp"])?;
        let file = self.volume.create_file(&pending).await?;
        let mut result = self.copy(path, file).await;
        if result.is_ok() {
            result = self.rename(&pending, backup).await;
        }
        if result.is_err() {
            let _ = self.remove(&pending, false).await;
            return result;
        }

        let first = self.volume.open_file(path).await?;
        let mut result = self.copy(temp, first).await;
        if result.is_ok() {
            result = self.remove(temp, false).await;
        }
        if result.is_ok() {
            result = self.remove(backup, false).await;
        }
        if result.is_err() && self.exists(backup).await {
            self.restore_first(backup, path).await?;
        }
        result
    }
}
