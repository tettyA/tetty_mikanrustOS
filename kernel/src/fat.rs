use crate::{file, global::Global};

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Bpb {
    pub jump_boot: [u8; 3],
    pub oem_name: [u8; 8],
    pub bytes_per_sector: u16,
    pub sectors_per_cluster: u8,
    pub reserved_sector_count: u16,
    pub num_fats: u8,
    pub root_entry_count: u16,
    pub total_sectors_16: u16,
    pub media: u8,
    pub fat_size_16: u16,
    pub sectors_per_track: u16,
    pub num_heads: u16,
    pub hidden_sectors: u32,
    pub total_sectors_32: u32,
    pub fat_size_32: u32,
    pub ext_flags: u16,
    pub fs_version: u16,
    pub root_cluster: u32,
    pub fs_info: u16,
    pub backup_boot_sector: u16,
    pub reserved: [u8; 12],
    pub drive_number: u8,
    pub reserved1: u8,
    pub boot_signature: u8,
    pub volume_id: u32,
    pub volume_label: [u8; 11],
    pub fs_type: [u8; 8],
}

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Attribute {
    ReadOnly = 0x01,
    Hidden = 0x02,
    System = 0x04,
    VolumeId = 0x08,
    Directory = 0x10,
    Archive = 0x20,
    LongName = 0x0f,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct DirectoryEntry {
    pub name: [u8; 11],
    pub attr: Attribute,
    pub ntres: u8,
    pub create_time_tenth: u8,
    pub create_time: u16,
    pub create_date: u16,
    pub last_access_date: u16,
    pub first_cluster_high: u16,
    pub write_time: u16,
    pub write_date: u16,
    pub first_cluster_low: u16,
    pub file_size: u32,
}

impl DirectoryEntry {
    pub fn first_cluster(&self) -> u32 {
        self.first_cluster_low as u32 | ((self.first_cluster_high as u32) << 16)
    }
}

pub static BOOT_VOLUME_IMAGE: Global<Option<usize>> = Global::new(None);

pub fn initialize(volume_image: *const u8) {
    BOOT_VOLUME_IMAGE.with(|bvi| *bvi = Some(volume_image as usize));
}

pub fn get_volume_image_addr() -> usize {
    BOOT_VOLUME_IMAGE.with(|bvi| bvi.expect("BOOT_VOLUME_IMAGE not initialized"))
}

pub fn boot_volume_image() -> Bpb {
    let addr = get_volume_image_addr();
    unsafe { core::ptr::read_unaligned(addr as *const Bpb) }
}

/// 指定されたクラスタ番号の先頭セクタが追いてあるメモリアドレスを返す
pub fn get_cluster_addr(cluster: usize) -> usize {
    let bpb = boot_volume_image();
    let sector_num = bpb.reserved_sector_count as usize
        + bpb.num_fats as usize * bpb.fat_size_32 as usize
        + (cluster - 2) * bpb.sectors_per_cluster as usize;
    let offset = sector_num * bpb.bytes_per_sector as usize;
    get_volume_image_addr() + offset
}

/// 指定されたクラスタの先頭セクタへのポインタを返す。
pub fn get_sector_by_cluster<T>(cluster: usize) -> *const T {
    get_cluster_addr(cluster) as *const T
}

/// 指定されたクラスタの先頭セクタへの可変ポインタを返す。
pub fn get_sector_by_cluster_mut<T>(cluster: usize) -> *mut T {
    get_cluster_addr(cluster) as *mut T
}

/// ディレクトリエントリの短名を基本名(8byte)と拡張子(3byte)に分割して取得する。
/// パディングされた空白文字は 0 に置き換えられる。
pub fn read_name(entry: &DirectoryEntry, base: &mut [u8; 9], ext: &mut [u8; 4]) {
    let name = entry.name;

    base[..8].copy_from_slice(&name[..8]);
    base[8] = 0;
    for i in (0..8).rev() {
        if base[i] == 0x20 {
            base[i] = 0;
        } else {
            break;
        }
    }

    ext[..3].copy_from_slice(&name[8..11]);
    ext[3] = 0;
    for i in (0..3).rev() {
        if ext[i] == 0x20 {
            ext[i] = 0;
        } else {
            break;
        }
    }
}

/// ディレクトリの名前を，"<base>"，あるいは"<base>.<ext>"形式の文字列にして返す。
pub fn format_name(entry: &DirectoryEntry) -> alloc::string::String {
    let mut base = [0u8; 9];
    let mut ext = [0u8; 4];
    read_name(entry, &mut base, &mut ext);

    let base_len = base.iter().position(|&c| c == 0).unwrap_or(0);
    let ext_len = ext.iter().position(|&c| c == 0).unwrap_or(0);
    let base_str = core::str::from_utf8(&base[..base_len]).unwrap_or("");
    let ext_str = core::str::from_utf8(&ext[..ext_len]).unwrap_or("");

    if ext_str.is_empty() {
        alloc::string::String::from(base_str)
    } else {
        alloc::format!("{}.{}", base_str, ext_str)
    }
}

pub const END_OF_CLUSTER_CHAIN: usize = 0x0fff_ffff;

pub fn bytes_per_cluster() -> usize {
    let bpb = boot_volume_image();
    bpb.bytes_per_sector as usize * bpb.sectors_per_cluster as usize
}

// クラスタチェーン末尾判定
pub fn is_end_of_clusterchain(cluster: usize) -> bool {
    cluster >= 0x0fff_fff8
}

// FAT 先頭アドレス取得を切り出し
pub fn get_fat() -> *mut u32 {
    let bpb = boot_volume_image();
    let fat_offset = bpb.reserved_sector_count as usize * bpb.bytes_per_sector as usize;
    (get_volume_image_addr() + fat_offset) as *mut u32
}

/// 指定されたクラスタの次のクラスタ番号を返す
/// 次のクラスタが存在しない場合は，END_OF_CLUSTER_CHAINを返す
pub fn next_cluster(cluster: usize) -> usize {
    let next = unsafe { get_fat().add(cluster).read_unaligned() };
    if is_end_of_clusterchain(next as usize) {
        END_OF_CLUSTER_CHAIN
    } else {
        next as usize
    }
}

/// ディレクトリエントリのファイル名と指定された名前(8.3)が一致するか判定する
pub fn name_is_equal(entry: &DirectoryEntry, name: &str) -> bool {
    let mut name83 = [0x20u8; 11];
    let mut i83 = 0;

    for &b in name.as_bytes() {
        if i83 >= 11 {
            break;
        }
        if b == b'.' {
            i83 = 8;
            continue;
        }
        name83[i83] = b.to_ascii_uppercase();
        i83 += 1;
    }

    entry.name == name83
}

/// パス文字列を最初の '/' で分割し、
/// (先頭のパス要素, '/' 以降の残りパス, '/' が含まれていたか) を返す。
/// `ABC/DEF/GHI` の場合， `("ABC",Some("DEF/GHI"),true)`
/// `JKL/` -> `("JKL", Some(""),true)`
fn next_path_element(path: &str) -> (&str, Option<&str>, bool) {
    match path.split_once('/') {
        Some((elem, rest)) => (elem, Some(rest), true),
        None => (path, None, false),
    }
}

/// 指定されたパスに対応するディレクトリエントリと、末尾（または途中）のスラッシュ有無を返す。
/// directory_cluster が 0 の場合、または path が '/' で始まる場合はルートディレクトリから検索する。
pub fn find_file(path: &str, mut directory_cluster: usize) -> (Option<DirectoryEntry>, bool) {
    let path = if let Some(stripped) = path.strip_prefix('/') {
        directory_cluster = boot_volume_image().root_cluster as usize;
        stripped
    } else {
        if directory_cluster == 0 {
            directory_cluster = boot_volume_image().root_cluster as usize
        }
        path
    };

    let (ptr, post_slash) = find_file_mut(path, directory_cluster);
    (ptr.map(|p| unsafe { *p }), post_slash)
}

/// 指定されたパスに対応するディレクトリエントリと、末尾（または途中）のスラッシュ有無を返す。
/// directory_cluster が 0 の場合、または path が '/' で始まる場合はルートディレクトリから検索する。
/// ディレクトリエントリへの可変ポインタを返す
pub fn find_file_mut(
    path: &str,
    mut directory_cluster: usize,
) -> (Option<*mut DirectoryEntry>, bool) {
    let path = if let Some(stripped) = path.strip_prefix('/') {
        directory_cluster = boot_volume_image().root_cluster as usize;
        stripped
    } else {
        if directory_cluster == 0 {
            directory_cluster = boot_volume_image().root_cluster as usize
        }
        path
    };

    let (path_elem, next_path, post_slash) = next_path_element(path);
    let path_last = next_path.is_none_or(|s| s.is_empty());

    while directory_cluster != END_OF_CLUSTER_CHAIN {
        let entries = unsafe {
            let ptr = get_sector_by_cluster_mut::<DirectoryEntry>(directory_cluster);

            let count = bytes_per_cluster() / core::mem::size_of::<DirectoryEntry>();

            core::slice::from_raw_parts_mut(ptr, count)
        };

        for entry in entries {
            if entry.name[0] == 0x00 {
                return (None, post_slash); // 以降に有効なエントリは存在しない
            } else if !name_is_equal(entry, path_elem) {
                continue;
            }
            if entry.attr == Attribute::Directory && !path_last {
                return find_file_mut(next_path.unwrap_or(""), entry.first_cluster() as usize);
            } else {
                // entry がディレクトリではないか、パスの末尾に来てしまったので探索をやめる
                return (Some(entry as *mut DirectoryEntry), post_slash);
            }
        }
        directory_cluster = next_cluster(directory_cluster);
    }
    (None, post_slash)
}

/// 指定されたディレクトリエントリが指すファイルの内容をすべて読み出して Vec<u8> で返す。
///
/// 本家 MikanOS の `fat::LoadFile` に相当する。
pub fn read_file(entry: &DirectoryEntry) -> alloc::vec::Vec<u8> {
    let mut remain_bytes = entry.file_size as usize;
    let mut file_buf = alloc::vec![0u8; remain_bytes];
    let mut offset = 0;
    let mut cluster = entry.first_cluster() as usize;

    while cluster != 0 && cluster != END_OF_CLUSTER_CHAIN && remain_bytes > 0 {
        let bytes_per_cluster = bytes_per_cluster();
        let copy_bytes = remain_bytes.min(bytes_per_cluster);
        let p = get_sector_by_cluster::<u8>(cluster);

        unsafe {
            let src = core::slice::from_raw_parts(p, copy_bytes);
            file_buf[offset..offset + copy_bytes].copy_from_slice(src);
        }

        offset += copy_bytes;
        remain_bytes -= copy_bytes;
        cluster = next_cluster(cluster);
    }
    file_buf.truncate(offset);
    file_buf
}

/// 指定したクラスタ数だけクラスタチェーンを伸ばし、最後尾のクラスタ番号を返す。
pub fn extend_cluster(mut eoc_cluster: usize, n: usize) -> usize {
    let fat = get_fat();
    unsafe {
        while !is_end_of_clusterchain(fat.add(eoc_cluster).read_unaligned() as usize) {
            eoc_cluster = fat.add(eoc_cluster).read_unaligned() as usize;
        }

        let mut num_allocated = 0;
        let mut current = eoc_cluster;
        let mut candidate = 2usize;

        while num_allocated < n {
            if core::hint::black_box(fat.add(candidate).read_unaligned() == 0) {
                fat.add(current).write_unaligned(candidate as u32);
                current = candidate;
                num_allocated += 1;
            }
            candidate += 1;
        }
        fat.add(current)
            .write_unaligned(END_OF_CLUSTER_CHAIN as u32);
        current
    }
}

/// 指定したディレクトリの空きエントリを 1 つ返す。
/// 満杯ならクラスタを 1 つ伸長してゼロ初期化した先頭エントリを返す。
pub fn allocate_entry(mut dir_cluster: usize) -> *mut DirectoryEntry {
    let entries_per_cluster = bytes_per_cluster() / core::mem::size_of::<DirectoryEntry>();
    loop {
        let dir = unsafe {
            let ptr = get_sector_by_cluster_mut::<DirectoryEntry>(dir_cluster);
            core::slice::from_raw_parts_mut(ptr, entries_per_cluster)
        };
        for entry in dir.iter_mut() {
            if entry.name[0] == 0 || entry.name[0] == 0xe5 {
                return entry as *mut DirectoryEntry;
            }
        }
        let next = next_cluster(dir_cluster);
        if next == END_OF_CLUSTER_CHAIN {
            break;
        }
        dir_cluster = next;
    }

    dir_cluster = extend_cluster(dir_cluster, 1);
    let dir = get_sector_by_cluster_mut::<DirectoryEntry>(dir_cluster);
    unsafe {
        core::ptr::write_bytes(dir as *mut u8, 0, bytes_per_cluster());
    }
    dir
}

/// ディレクトリエントリに 8.3 短ファイル名をセットする。
pub fn set_file_name(entry: &mut DirectoryEntry, name: &str) {
    entry.name.fill(b' ');
    let (base, ext) = match name.rsplit_once('.') {
        Some((b, e)) => (b.as_bytes(), e.as_bytes()),
        None => (name.as_bytes(), b"".as_slice()),
    };
    for (dst, &src) in entry.name[..8].iter_mut().zip(base.iter()) {
        *dst = src.to_ascii_uppercase();
    }
    for (dst, &src) in entry.name[8..11].iter_mut().zip(ext.iter()) {
        *dst = src.to_ascii_uppercase();
    }
}

/// 指定されたパスに新規ファイルエントリを作成する。
pub fn create_file(path: &str) -> crate::error::Result<*mut DirectoryEntry> {
    let mut parent_dir_cluster = boot_volume_image().root_cluster as usize;
    let mut filename = path;

    if let Some((parent_dir_name, rest)) = path.rsplit_once('/') {
        if rest.is_empty() {
            return Err(crate::error::KernelError::IsDirectory);
        }
        filename = rest;

        if !parent_dir_name.is_empty() {
            let (Some(parent_dir), _) = find_file(parent_dir_name, 0) else {
                return Err(crate::error::KernelError::NoSuchEntry);
            };
            parent_dir_cluster = parent_dir.first_cluster() as usize;
        }
    }

    let dir_ptr = allocate_entry(parent_dir_cluster);
    if dir_ptr.is_null() {
        return Err(crate::error::KernelError::NoEnoughMemory);
    }
    let dir = unsafe { &mut *dir_ptr };
    set_file_name(dir, filename);
    dir.attr = Attribute::Archive;
    dir.file_size = 0;
    Ok(dir_ptr)
}

/// 指定した数の空きクラスタからなるチェーンを構築して，先頭クラスタ番号を返す
pub fn allocate_cluster_chain(n: usize) -> usize {
    let fat = get_fat();
    let mut first_cluster = 2usize;
    unsafe {
        loop {
            if core::hint::black_box(fat.add(first_cluster).read_unaligned()) == 0 {
                fat.add(first_cluster)
                    .write_unaligned(END_OF_CLUSTER_CHAIN as u32);
                break;
            }
            first_cluster += 1;
        }
    }

    if n > 1 {
        extend_cluster(first_cluster, n - 1);
    }
    first_cluster
}

/// 開いたファイルの読み取り一を保持し，少しずつ読み出すための構造体
pub struct FileDescriptor {
    fat_entry: *mut DirectoryEntry,
    rd_off: usize,
    rd_cluster: usize,
    rd_cluster_off: usize,
    wr_off: usize,
    wr_cluster: usize,
    wr_cluster_off: usize,
}

impl FileDescriptor {
    pub fn new(fat_entry: *mut DirectoryEntry) -> Self {
        Self {
            fat_entry,
            rd_off: 0,
            rd_cluster: 0,
            rd_cluster_off: 0,
            wr_off: 0,
            wr_cluster: 0,
            wr_cluster_off: 0,
        }
    }
}

impl file::FileDescriptor for FileDescriptor {
    fn read(&mut self, buf: &mut [u8]) -> usize {
        let entry = unsafe { &*self.fat_entry };
        if self.rd_cluster == 0 {
            self.rd_cluster = entry.first_cluster() as usize;
        }

        let remain = (entry.file_size as usize).saturating_sub(self.rd_off);
        let len = buf.len().min(remain);
        let cluster_bytes = bytes_per_cluster();

        let mut total = 0;
        while total < len {
            if self.rd_cluster == 0 || self.rd_cluster == END_OF_CLUSTER_CHAIN {
                break;
            }
            let sec = unsafe {
                let ptr = get_sector_by_cluster::<u8>(self.rd_cluster);
                core::slice::from_raw_parts(ptr, cluster_bytes)
            };

            let n = (len - total).min(cluster_bytes - self.rd_cluster_off);
            buf[total..total + n]
                .copy_from_slice(&sec[self.rd_cluster_off..self.rd_cluster_off + n]);

            total += n;

            self.rd_cluster_off += n;
            if self.rd_cluster_off == cluster_bytes {
                self.rd_cluster = next_cluster(self.rd_cluster);
                self.rd_cluster_off = 0;
            }
        }

        self.rd_off += total;

        total
    }

    fn write(&mut self, buf: &[u8]) -> usize {
        if buf.is_empty() {
            return 0;
        }
        let cluster_bytes = bytes_per_cluster();
        let num_cluster = |bytes: usize| bytes.div_ceil(cluster_bytes);

        let entry = unsafe { &mut *self.fat_entry };

        if self.wr_cluster == 0 {
            if entry.first_cluster() != 0 {
                self.wr_cluster = entry.first_cluster() as usize;
            } else {
                self.wr_cluster = allocate_cluster_chain(num_cluster(buf.len()));
                entry.first_cluster_low = (self.wr_cluster & 0xffff) as u16;
                entry.first_cluster_high = ((self.wr_cluster >> 16) & 0xffff) as u16;
            }
        }

        let mut total = 0;
        while total < buf.len() {
            if self.wr_cluster_off == cluster_bytes {
                let next = next_cluster(self.wr_cluster);
                if next == END_OF_CLUSTER_CHAIN {
                    self.wr_cluster =
                        extend_cluster(self.wr_cluster, num_cluster(buf.len() - total));
                } else {
                    self.wr_cluster = next;
                }
                self.wr_cluster_off = 0;
            }

            let sec = unsafe {
                let ptr = get_sector_by_cluster_mut::<u8>(self.wr_cluster);
                core::slice::from_raw_parts_mut(ptr, cluster_bytes)
            };
            let n = (buf.len() - total).min(cluster_bytes - self.wr_cluster_off);
            sec[self.wr_cluster_off..self.wr_cluster_off + n]
                .copy_from_slice(&buf[total..total + n]);
            total += n;
            self.wr_cluster_off += n;
        }
        self.wr_off += total;
        entry.file_size = self.wr_off as u32;
        total
    }
}
