#![cfg(target_os = "linux")]

mod network;

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use netfiles_client::ShareAccess;
use netfiles_vfs_fuse::MountedShare;
use network::{Network, start_host, storage};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const ESTALE: i32 = 116;
const EPERM: i32 = 1;

struct Mounted {
    network: Network,
    mountpoint: tempfile::TempDir,
    stop: oneshot::Sender<()>,
    serving: JoinHandle<std::io::Result<()>>,
}

impl Mounted {
    async fn start(level: ShareAccess) -> Self {
        let network = start_host(level).await;
        let client = Arc::new(network.mount(&storage()).await.unwrap());
        let mountpoint = tempfile::tempdir().unwrap();
        let mounted = MountedShare::mount(client, mountpoint.path()).unwrap();
        let (stop, stopped) = oneshot::channel();
        let serving = tokio::spawn(mounted.serve_until(async {
            let _ = stopped.await;
        }));
        Self {
            network,
            mountpoint,
            stop,
            serving,
        }
    }

    fn path(&self) -> PathBuf {
        self.mountpoint.path().to_path_buf()
    }

    fn host_path(&self) -> PathBuf {
        self.network.share_dir.path().to_path_buf()
    }

    async fn run<T: Send + 'static>(
        &self,
        steps: impl FnOnce(&Path, &Path) -> T + Send + 'static,
    ) -> T {
        let (mount, host) = (self.path(), self.host_path());
        tokio::task::spawn_blocking(move || steps(&mount, &host))
            .await
            .unwrap()
    }

    async fn unmount(self) {
        self.stop.send(()).unwrap();
        self.serving.await.unwrap().unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs /dev/fuse and fusermount3"]
async fn real_file_operations() {
    let mounted = Mounted::start(ShareAccess::ReadWrite).await;
    mounted
        .run(|mount, host| {
            fs::write(mount.join("a.txt"), "hello").unwrap();
            let mut file = OpenOptions::new()
                .append(true)
                .open(mount.join("a.txt"))
                .unwrap();
            file.write_all(b" world").unwrap();
            drop(file);
            assert_eq!(
                fs::read_to_string(host.join("a.txt")).unwrap(),
                "hello world"
            );

            fs::create_dir_all(mount.join("src/nested")).unwrap();
            fs::write(mount.join("src/nested/lib.rs"), "fn main() {}").unwrap();
            fs::rename(mount.join("src"), mount.join("moved")).unwrap();
            assert_eq!(
                fs::read_to_string(mount.join("moved/nested/lib.rs")).unwrap(),
                "fn main() {}"
            );

            fs::write(mount.join("config.tmp"), "new").unwrap();
            fs::write(mount.join("config"), "old").unwrap();
            fs::rename(mount.join("config.tmp"), mount.join("config")).unwrap();
            assert_eq!(fs::read_to_string(mount.join("config")).unwrap(), "new");

            let mut names: Vec<String> = fs::read_dir(mount)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            assert_eq!(names, ["a.txt", "config", "moved"]);

            let created = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(mount.join("a.txt"));
            assert_eq!(created.unwrap_err().kind(), ErrorKind::AlreadyExists);

            let file = OpenOptions::new()
                .write(true)
                .open(mount.join("a.txt"))
                .unwrap();
            file.set_len(5).unwrap();
            file.set_modified(UNIX_EPOCH + Duration::from_secs(1_000_000_000))
                .unwrap();
            drop(file);
            let metadata = fs::metadata(mount.join("a.txt")).unwrap();
            assert_eq!(metadata.len(), 5);
            assert_eq!(
                metadata.modified().unwrap(),
                UNIX_EPOCH + Duration::from_secs(1_000_000_000)
            );

            fs::set_permissions(mount.join("a.txt"), fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(
                fs::metadata(host.join("a.txt"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );

            let not_empty = fs::remove_dir(mount.join("moved")).unwrap_err();
            assert_eq!(not_empty.kind(), ErrorKind::DirectoryNotEmpty);
            fs::remove_dir_all(mount.join("moved")).unwrap();
            fs::remove_file(mount.join("config")).unwrap();
            assert!(!host.join("moved").exists());
            assert!(!host.join("config").exists());

            let link = symlink("a.txt", mount.join("link")).unwrap_err();
            assert_eq!(link.raw_os_error(), Some(EPERM));
        })
        .await;
    mounted.unmount().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs /dev/fuse and fusermount3"]
async fn large_files_round_trip() {
    let mounted = Mounted::start(ShareAccess::ReadWrite).await;
    mounted
        .run(|mount, host| {
            let content: Vec<u8> = (0..5 * 1024 * 1024 + 3).map(|i| (i % 253) as u8).collect();
            let mut file = File::create(mount.join("big.bin")).unwrap();
            file.write_all(&content).unwrap();
            file.sync_all().unwrap();
            drop(file);
            assert_eq!(fs::read(host.join("big.bin")).unwrap(), content);

            let mut file = File::open(mount.join("big.bin")).unwrap();
            file.seek(SeekFrom::Start(4 * 1024 * 1024)).unwrap();
            let mut tail = Vec::new();
            file.read_to_end(&mut tail).unwrap();
            assert_eq!(tail, &content[4 * 1024 * 1024..]);
        })
        .await;
    mounted.unmount().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs /dev/fuse and fusermount3"]
async fn changes_on_the_host_make_open_writers_stale() {
    let mounted = Mounted::start(ShareAccess::ReadWrite).await;
    mounted
        .run(|mount, host| {
            fs::write(mount.join("shared.txt"), "first").unwrap();
            let mut writer = OpenOptions::new()
                .write(true)
                .open(mount.join("shared.txt"))
                .unwrap();
            fs::write(host.join("shared.txt"), "changed on the host").unwrap();
            let lost = writer.write_all(b"FIRST");
            assert_eq!(lost.unwrap_err().raw_os_error(), Some(ESTALE));
            drop(writer);
            assert_eq!(
                fs::read_to_string(host.join("shared.txt")).unwrap(),
                "changed on the host"
            );

            let mut reopened = OpenOptions::new()
                .append(true)
                .open(mount.join("shared.txt"))
                .unwrap();
            reopened.write_all(b"!").unwrap();
        })
        .await;
    mounted.unmount().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs /dev/fuse and fusermount3"]
async fn read_only_shares_mount_read_only() {
    let mounted = Mounted::start(ShareAccess::ReadOnly).await;
    mounted
        .run(|mount, _| {
            let refused = fs::write(mount.join("x"), "x").unwrap_err();
            assert_eq!(refused.kind(), ErrorKind::ReadOnlyFilesystem);
        })
        .await;
    mounted.unmount().await;
}
