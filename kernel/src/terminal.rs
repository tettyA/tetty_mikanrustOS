use alloc::{boxed::Box, collections::VecDeque, format, rc::Rc, string::String};
use core::cell::RefCell;

use crate::{
    error::Result,
    file::FileDescriptor,
    font::{write_ascii, write_string},
    graphics::{Rectangle, Vector2D, fill_rectangle, to_color},
    keyboard::modifier,
    layer::LAYER_MANAGER,
    loader::{ArgVector, load_elf},
    message::{LayerOperation, Message},
    pci,
    task::{
        self, clear_current_task_files, open_current_task_file, receive_message,
        set_current_task_dpaging_range,
    },
    window::{MARGIN_X, MARGIN_Y, TOP_LEFT_MARGIN, Window, draw_terminal},
};

struct Pml4Guard;
impl Drop for Pml4Guard {
    fn drop(&mut self) {
        if let Err(err) = free_pml4() {
            crate::printk!("failed to free pml4: {}\n", err);
        }
    }
}

/// 現在のタスク用に新しい PML4 を確保し、カーネル空間（前半256エントリ）をコピーして CR3 を切り替える
fn setup_pml4() -> Result<Pml4Guard> {
    let pml4 = crate::paging::new_page_map()?;
    let current_pml4 = crate::task::read_cr3() as *const crate::paging::PageMapEntry;
    unsafe {
        // 下位半分（カーネルの恒等写像空間: 256エントリ = 2048バイト）だけをコピーする
        core::ptr::copy_nonoverlapping(current_pml4, pml4, 256);
    }
    let cr3 = pml4 as u64;
    crate::paging::set_cr3(cr3);
    crate::task::set_current_task_cr3(cr3);
    Ok(Pml4Guard)
}
/// CR3 をカーネル用ページテーブルに戻し、アプリ用 PML4 自体の物理フレームを解放する
fn free_pml4() -> Result<()> {
    let cr3 = crate::task::current_task_cr3();
    crate::task::set_current_task_cr3(0);
    crate::paging::reset_cr3();
    let frame = crate::memory_manager::FrameID {
        id: (cr3 as usize) / crate::memory_manager::BYTES_PER_FRAME,
    };
    crate::memory_manager::MEMORY_MANAGER.with(|mm| mm.free(frame, 1))
}

fn list_all_entries(term: &mut Terminal, mut dir_cluster: usize) {
    let entries_per_cluster =
        crate::fat::bytes_per_cluster() / core::mem::size_of::<crate::fat::DirectoryEntry>();

    while dir_cluster != crate::fat::END_OF_CLUSTER_CHAIN {
        let dir = unsafe {
            let ptr = crate::fat::get_sector_by_cluster::<crate::fat::DirectoryEntry>(dir_cluster);
            core::slice::from_raw_parts(ptr, entries_per_cluster)
        };

        for entry in dir {
            if entry.name[0] == 0x00 {
                // このエントリ以降すべて未使用
                return;
            } else if entry.name[0] == 0xe5 {
                continue;
            } else if entry.attr == crate::fat::Attribute::LongName {
                continue;
            }

            let name = crate::fat::format_name(entry);
            term.print(&name);
            term.print("\n");
        }

        dir_cluster = crate::fat::next_cluster(dir_cluster);
    }
}
//pub static TERMINALS: Global<BTreeMap<u64, *mut Terminal>> = Global::new(BTreeMap::new());
pub struct Terminal {
    task_id: u64,
    window: Option<Rc<RefCell<Window>>>,
    layer_id: u32,
    cursor: Vector2D<usize>,
    cursor_visible: bool,
    line_buf: [u8; Self::LINE_MAX],
    linebuf_index: usize,
    cmd_history: VecDeque<[u8; Self::LINE_MAX]>,
    cmd_history_index: i32,
    show_window: bool,
}

impl Terminal {
    pub const ROWS: usize = 15;
    pub const COLUMNS: usize = 60;
    pub const LINE_MAX: usize = 128;

    pub fn new(task_id: u64, show_window: bool) -> Self {
        let (layer_id, window) = if show_window {
            let (layer_id, window) = LAYER_MANAGER.with(|lm| {
                let lm = lm.as_mut().unwrap();
                let pixel_format = lm.pixel_format();
                let width = Self::COLUMNS * 8 + 8 + MARGIN_X;
                let height = Self::ROWS * 16 + 8 + MARGIN_Y;
                let window = Rc::new(RefCell::new(Window::new_toplevel(
                    width,
                    height,
                    pixel_format,
                    "tettyATerm",
                )));
                let inner_size = window.borrow().inner_size();

                draw_terminal(
                    &window.borrow_mut().inner_writer(),
                    Vector2D { x: 0, y: 0 },
                    inner_size,
                );

                let layer_id = lm
                    .new_layer()
                    .set_window(window.clone())
                    .set_draggable(true)
                    .id;

                (layer_id, window)
            });
            (layer_id, Some(window))
        } else {
            (0, None)
        };

        let mut cmd_history = VecDeque::with_capacity(8);
        cmd_history.resize(8, [0; Self::LINE_MAX]);

        let mut term = Self {
            task_id,
            window,
            layer_id,
            cursor: Vector2D { x: 0, y: 0 },
            cursor_visible: false,
            line_buf: [0; Self::LINE_MAX],
            linebuf_index: 0,
            cmd_history,
            cmd_history_index: -1,
            show_window,
        };
        if show_window {
            term.print(">");
        }
        term
    }

    pub fn layer_id(&self) -> u32 {
        self.layer_id
    }

    fn calc_cursor_pos(&self) -> Vector2D<usize> {
        Vector2D {
            x: TOP_LEFT_MARGIN.x + 4 + 8 * self.cursor.x,
            y: TOP_LEFT_MARGIN.y + 4 + 16 * self.cursor.y,
        }
    }

    pub fn blink_cursor(&mut self) -> Rectangle<i32> {
        self.cursor_visible = !self.cursor_visible;

        self.draw_cursor(self.cursor_visible);

        Rectangle {
            pos_lu: Vector2D {
                x: self.calc_cursor_pos().x as i32,
                y: self.calc_cursor_pos().y as i32,
            },
            size: Vector2D { x: 7, y: 15 },
        }
    }

    fn draw_cursor(&mut self, visible: bool) {
        let Some(window) = &self.window else {
            return;
        };
        let color = if visible {
            to_color(0xffffff)
        } else {
            to_color(0x000000)
        };

        let pos = self.calc_cursor_pos();

        crate::graphics::fill_rectangle(
            &window.borrow_mut().writer(),
            &pos,
            &Vector2D { x: 7, y: 15 },
            &color,
        );
    }

    fn scroll1(&mut self) {
        let Some(window) = &self.window else {
            return;
        };
        let move_src = Rectangle {
            pos_lu: Vector2D {
                x: (TOP_LEFT_MARGIN.x + 4) as i32,
                y: (TOP_LEFT_MARGIN.y + 4 + 16) as i32,
            },
            size: Vector2D {
                x: (8 * Self::COLUMNS) as i32,
                y: (16 * (Self::ROWS - 1)) as i32,
            },
        };

        window.borrow_mut().window_move(
            Vector2D {
                x: (TOP_LEFT_MARGIN.x + 4) as i32,
                y: (TOP_LEFT_MARGIN.y + 4) as i32,
            },
            &move_src,
        );

        fill_rectangle(
            &window.borrow_mut().inner_writer(),
            &Vector2D {
                x: 4,
                y: 4 + 16 * self.cursor.y,
            },
            &Vector2D {
                x: 8 * Self::COLUMNS,
                y: 16,
            },
            &to_color(0),
        );
    }

    fn newline(&mut self) {
        self.cursor.x = 0;
        if self.cursor.y < Self::ROWS - 1 {
            self.cursor.y += 1;
        } else {
            self.scroll1();
        }
    }
    pub fn print_char(&mut self, c: u8) {
        if c == b'\n' {
            self.newline();
        } else {
            if let Some(window) = &self.window {
                let pos = self.calc_cursor_pos();
                write_ascii(
                    &window.borrow_mut().writer(),
                    pos.x,
                    pos.y,
                    c,
                    &to_color(0xffffff),
                );
            }

            if self.cursor.x == Self::COLUMNS - 1 {
                self.newline();
            } else {
                self.cursor.x += 1;
            }
        }
    }

    pub fn print(&mut self, s: &str) {
        self.print_bytes(s.as_bytes());
    }

    pub fn print_bytes(&mut self, bytes: &[u8]) {
        let Some((draw_pos, draw_size)) =
            x86_64::instructions::interrupts::without_interrupts(|| {
                let cursor_before = self.calc_cursor_pos();
                self.draw_cursor(false);
                for &c in bytes {
                    self.print_char(c);
                }
                self.draw_cursor(true);
                let window = self.window.as_ref()?;

                let cursor_after = self.calc_cursor_pos();
                let draw_pos = Vector2D {
                    x: TOP_LEFT_MARGIN.x as i32,
                    y: cursor_before.y as i32,
                };
                let inner_size = window.borrow().inner_size();
                let draw_size = Vector2D {
                    x: inner_size.x as i32,
                    y: (cursor_after.y as i32 - cursor_before.y as i32) + 16,
                };
                Some((draw_pos, draw_size))
            })
        else {
            return;
        };
        let area = Rectangle {
            pos_lu: draw_pos,
            size: draw_size,
        };
        let _ = task::send_message(
            1,
            Message::Layer {
                op: LayerOperation::DrawArea { area },
                layer_id: self.layer_id,
                src_task: self.task_id,
            },
        );
    }
    fn execute_line(&mut self) {
        let line_buf = self.line_buf;
        let linebuf_index = self.linebuf_index;
        self.linebuf_index = 0;
        let line = core::str::from_utf8(&line_buf[..linebuf_index]).unwrap_or("");
        let (command, first_arg) = match line.split_once(' ') {
            Some((cmd, arg)) => (cmd, Some(arg)),
            None => (line, None),
        };
        if command == "echo" {
            if let Some(arg) = first_arg {
                self.print(arg);
            }
            self.print("\n");
        } else if command == "clear" {
            x86_64::instructions::interrupts::without_interrupts(|| {
                if let Some(window) = &self.window {
                    fill_rectangle(
                        &window.borrow_mut().inner_writer(),
                        &Vector2D { x: 4, y: 4 },
                        &Vector2D {
                            x: 8 * Self::COLUMNS,
                            y: 16 * Self::ROWS,
                        },
                        &to_color(0),
                    );
                }
            });
            self.cursor.y = 0;
        } else if command == "lspci" {
            for i in 0..pci::num_device() {
                let dev = pci::devices(i);
                let vendor_id = pci::ReadVendorId(&dev);

                let s = format!(
                    "{:02x}:{:02x}.{} vend={:04x} head={:02x} class={:02x}.{:02x}.{:02x}\n",
                    dev.bus,
                    dev.device,
                    dev.function,
                    vendor_id,
                    dev.header_type,
                    dev.class_code.base,
                    dev.class_code.sub,
                    dev.class_code.interface
                );
                self.print(&s);
            }
        } else if command == "ls" {
            match first_arg {
                None | Some("") => {
                    let root_cluster = crate::fat::boot_volume_image().root_cluster as usize;
                    list_all_entries(self, root_cluster);
                }
                Some(arg) => match crate::fat::find_file(arg, 0) {
                    (None, _) => {
                        self.print("No such file or directory: ");
                        self.print(arg);
                        self.print("\n");
                    }
                    (Some(dir), _) if dir.attr == crate::fat::Attribute::Directory => {
                        list_all_entries(self, dir.first_cluster() as usize);
                    }
                    (Some(dir), post_slash) => {
                        let name = crate::fat::format_name(&dir);
                        if post_slash {
                            self.print(&name);
                            self.print(" is not a directory\n");
                        } else {
                            self.print(&name);
                            self.print("\n");
                        }
                    }
                },
            }
        } else if command == "cat" {
            let file_name = first_arg.unwrap_or("");
            match crate::fat::find_file(file_name, 0) {
                (None, _) => {
                    self.print(&format!("no such file: {}\n", file_name));
                }
                (Some(entry), true) if entry.attr != crate::fat::Attribute::Directory => {
                    let name = crate::fat::format_name(&entry);
                    self.print(&name);
                    self.print(" is not a directory\n");
                }
                (Some(entry), _) => {
                    let file_buf = crate::fat::read_file(&entry);
                    x86_64::instructions::interrupts::without_interrupts(|| {
                        self.draw_cursor(false);
                        for &byte in &file_buf {
                            self.print_char(byte);
                        }
                        self.draw_cursor(true);
                    });
                }
            }
        } else if command == "noterm" {
            let data = first_arg
                .map(|arg| Box::into_raw(Box::new(String::from(arg))) as i64)
                .unwrap_or(0);
            crate::task::TASK_MANAGER.with(|tm| {
                let tm = tm.as_mut().unwrap();
                let id = tm.new_task().init_context(task_terminal, data).id();
                let _ = tm.wakeup(id, None);
            });
        } else if !command.is_empty() {
            match crate::fat::find_file(command, 0) {
                (None, _) => {
                    self.print("no such command: ");
                    self.print(command);
                    self.print("\n");
                }
                (Some(entry), true) if entry.attr != crate::fat::Attribute::Directory => {
                    let name = crate::fat::format_name(&entry);
                    self.print(&name);
                    self.print(" is not a directory\n");
                }
                (Some(entry), _) => {
                    if let Err(err) = self.execute_file(&entry, command, first_arg) {
                        self.print("failed to exec file: ");
                        self.print(&format!("{}", err));
                        self.print("\n");
                    }
                }
            }
        }
    }

    fn execute_file(
        &mut self,
        file_entry: &crate::fat::DirectoryEntry,
        command: &str,
        first_arg: Option<&str>,
    ) -> Result<()> {
        let file_buf = crate::fat::read_file(file_entry);

        // ELF 形式ではない場合はフラットバイナリとして実行
        if !file_buf.starts_with(b"\x7fELF") {
            return Err(crate::error::KernelError::InvalidFile);
        }

        let _pml4 = setup_pml4()?;

        let app = load_elf(&file_buf)?;
        let argv = ArgVector::new(command, first_arg);

        let term_ptr = self as *mut Terminal;
        // fd = 0 (stdin), 1 (stdout), 2 (stderr)
        for _ in 0..3 {
            open_current_task_file(Box::new(TerminalFileDescriptor::new(
                self.task_id,
                term_ptr,
            )));
        }

        // ELF末尾を切り上げた次の4KiBページ境界をデマンドページングの開始位置に設定
        let elf_next_page = (app.last_addr() + 4095) & 0xffff_ffff_ffff_f000;
        set_current_task_dpaging_range(elf_next_page, elf_next_page);

        x86_64::instructions::interrupts::enable();
        let ret = app.call(&argv);
        set_current_task_dpaging_range(0, 0); // アプリ終了後は範囲をリセットしておく
        clear_current_task_files();
        self.print(&format!("app exist. ret = {}\n", ret));
        Ok(())
    }

    /// direction = -1 -> 進む +1 -> 戻る
    fn history_updown(&mut self, direction: i32) -> Rectangle<i32> {
        if direction == -1 && self.cmd_history_index >= 0 {
            self.cmd_history_index -= 1;
        } else if direction == 1 && (self.cmd_history_index + 1) < self.cmd_history.len() as i32 {
            self.cmd_history_index += 1;
        }
        self.cursor.x = 1;
        let first_pos = self.calc_cursor_pos();

        let draw_area = Rectangle {
            pos_lu: Vector2D {
                x: first_pos.x as i32,
                y: first_pos.y as i32,
            },
            size: Vector2D {
                x: (8 * (Self::COLUMNS - 1)) as i32,
                y: 16,
            },
        };
        if let Some(window) = &self.window {
            fill_rectangle(
                &window.borrow_mut().writer(),
                &first_pos,
                &Vector2D {
                    x: 8 * (Self::COLUMNS - 1),
                    y: 16,
                },
                &to_color(0),
            );
        }
        let history: &[u8] = if self.cmd_history_index >= 0 {
            let entry = &self.cmd_history[self.cmd_history_index as usize];
            let len = entry.iter().position(|&c| c == 0).unwrap_or(entry.len());
            &entry[..len]
        } else {
            b""
        };

        self.line_buf[..history.len()].copy_from_slice(history);
        self.line_buf[history.len()..].fill(0);
        self.linebuf_index = history.len();

        let s = core::str::from_utf8(history).unwrap_or("");
        if let Some(window) = &self.window {
            write_string(
                &window.borrow_mut().writer(),
                first_pos.x,
                first_pos.y,
                s,
                &to_color(0xffffff),
            );
        }
        self.cursor.x = self.linebuf_index + 1;

        draw_area
    }
    pub fn input_key(&mut self, _modifier: u8, _keycode: u8, ascii: char) -> Rectangle<i32> {
        let mut draw_area = x86_64::instructions::interrupts::without_interrupts(|| {
            self.draw_cursor(false);

            Rectangle {
                pos_lu: Vector2D {
                    x: self.calc_cursor_pos().x as i32,
                    y: self.calc_cursor_pos().y as i32,
                },
                size: Vector2D { x: 8 * 2, y: 16 },
            }
        });

        if ascii == '\n' {
            self.line_buf[self.linebuf_index..].fill(0); // 最後を0埋め
            if self.linebuf_index > 0 {
                self.cmd_history.pop_back();
                self.cmd_history.push_front(self.line_buf);
            }
            self.cmd_history_index = -1;

            x86_64::instructions::interrupts::without_interrupts(|| {
                self.newline();
            });
            self.execute_line();
            self.print(">");
            x86_64::instructions::interrupts::without_interrupts(|| {
                if let Some(window) = &self.window {
                    draw_area.pos_lu = Vector2D {
                        x: TOP_LEFT_MARGIN.x as i32,
                        y: TOP_LEFT_MARGIN.y as i32,
                    };
                    let inner_size = window.borrow().inner_size();
                    draw_area.size = Vector2D {
                        x: inner_size.x as i32,
                        y: inner_size.y as i32,
                    };
                }
            });
        } else {
            x86_64::instructions::interrupts::without_interrupts(|| {
                if ascii == '\x08' {
                    // Backspace
                    if self.cursor.x > 0 {
                        self.cursor.x -= 1;
                        if let Some(window) = &self.window {
                            fill_rectangle(
                                &window.borrow_mut().writer(),
                                &self.calc_cursor_pos(),
                                &Vector2D { x: 8, y: 16 },
                                &to_color(0),
                            );
                        }
                        draw_area.pos_lu = Vector2D {
                            x: self.calc_cursor_pos().x as i32,
                            y: self.calc_cursor_pos().y as i32,
                        };
                        if self.linebuf_index > 0 {
                            self.linebuf_index -= 1;
                        }
                    }
                } else if _keycode == 0x51 {
                    draw_area = self.history_updown(-1);
                } else if _keycode == 0x52 {
                    draw_area = self.history_updown(1);
                } else if ascii != '\0' {
                    if self.cursor.x < Self::COLUMNS - 1 && self.linebuf_index < Self::LINE_MAX - 1
                    {
                        self.line_buf[self.linebuf_index] = ascii as u8;
                        self.linebuf_index += 1;
                        let pos = self.calc_cursor_pos();
                        if let Some(window) = &self.window {
                            write_ascii(
                                &window.borrow_mut().writer(),
                                pos.x,
                                pos.y,
                                ascii as u8,
                                &to_color(0xffffff),
                            );
                        }
                        self.cursor.x += 1;
                    }
                }
            });
        }
        x86_64::instructions::interrupts::without_interrupts(|| {
            self.draw_cursor(true);
        });
        draw_area
    }
}

pub extern "C" fn task_terminal(task_id: u64, data: i64, _arg3: u64, _arg4: u64) {
    let command_line: Option<String> = if data != 0 {
        Some(unsafe { *Box::from_raw(data as *mut String) })
    } else {
        None
    };
    let show_window = command_line.is_none();

    let mut terminal = Terminal::new(task_id, show_window);
    let layer_id = terminal.layer_id();

    //TERMINALS.with(|map| map.insert(task_id, &mut terminal as *mut Terminal));

    if show_window {
        crate::layer::register_layer_task(layer_id, task_id);

        LAYER_MANAGER.with(|lm| {
            let Some(lm) = lm.as_mut() else { return };
            lm.move_layer(layer_id, Vector2D { x: 100, y: 200 });
            lm.activate(layer_id);
        });
    }
    if let Some(cmd) = command_line {
        for ch in cmd.chars() {
            terminal.input_key(0, 0, ch);
        }
        terminal.input_key(0, 0, '\n');
    }
    //
    let add_blink_timer = |t: u64| {
        x86_64::instructions::interrupts::without_interrupts(|| {
            crate::timer::TIMER_MANAGER.with(|tm| {
                if let Some(tm) = tm.as_mut() {
                    tm.add_timer(&crate::timer::Timer::new(
                        t + (crate::timer::TIMER_FREQ as f64 * 0.5) as u64,
                        1,
                        task_id,
                    ));
                }
            })
        })
    };

    let currnet_tick = x86_64::instructions::interrupts::without_interrupts(|| {
        crate::timer::TIMER_MANAGER.with(|tm| tm.as_ref().map_or(0, |tm| tm.get_tick()))
    });
    add_blink_timer(currnet_tick);
    let mut window_isactive = false;
    loop {
        x86_64::instructions::interrupts::disable();
        let Some(msg) = receive_message(task_id) else {
            let _ = task::sleep(task_id);
            x86_64::instructions::interrupts::enable();
            continue;
        };

        x86_64::instructions::interrupts::enable();

        match msg {
            Message::TimerTimeout { timeout, .. } => {
                // 次の0.5秒後のタイマーを登録
                add_blink_timer(timeout);
                // ウィンドウがアクティブな場合のみカーソルを点滅描画する
                if show_window && window_isactive {
                    let area = x86_64::instructions::interrupts::without_interrupts(|| {
                        terminal.blink_cursor()
                    });
                    let _ = task::send_message(
                        1,
                        Message::Layer {
                            op: LayerOperation::DrawArea { area },
                            layer_id,
                            src_task: task_id,
                        },
                    );
                }
            }
            Message::KeyPush {
                keycode,
                modifier,
                ascii,
                press,
            } => {
                if press {
                    let area = terminal.input_key(modifier, keycode, ascii);

                    if show_window {
                        let _ = task::send_message(
                            1,
                            Message::Layer {
                                op: LayerOperation::DrawArea { area },
                                layer_id,
                                src_task: task_id,
                            },
                        );
                    }
                }
            }
            Message::WindowActive { activate } => {
                window_isactive = activate;
            }
            _ => {}
        }
    }
}

pub struct TerminalFileDescriptor {
    task_id: u64,
    term: *mut Terminal,
}

impl TerminalFileDescriptor {
    pub fn new(task_id: u64, term: *mut Terminal) -> Self {
        Self { task_id, term }
    }
}

impl FileDescriptor for TerminalFileDescriptor {
    fn read(&mut self, buf: &mut [u8]) -> usize {
        if buf.is_empty() {
            return 0;
        }

        loop {
            x86_64::instructions::interrupts::disable();
            let Some(msg) = receive_message(self.task_id) else {
                let _ = task::sleep(self.task_id);
                x86_64::instructions::interrupts::enable();
                continue;
            };
            x86_64::instructions::interrupts::enable();

            let Message::KeyPush {
                keycode,
                modifier: mod_bits,
                ascii,
                press: true,
            } = msg
            else {
                continue;
            };

            // 修飾(Ctrl)が押されているかどうか?
            if (mod_bits & (modifier::CONTROL | modifier::RCONTROL)) != 0 {
                let s = [b'^', (ascii as u8).to_ascii_uppercase()];

                unsafe {
                    (*self.term).print_bytes(&s);
                }
                if keycode == 7 {
                    return 0; // Ctrl + D で終了
                }
                continue;
            }
            buf[0] = ascii as u8;

            unsafe {
                (*self.term).print_bytes(&buf[..1]);
            }
            return 1;
        }
    }
    fn write(&mut self, buf: &[u8]) -> usize {
        unsafe {
            (*self.term).print_bytes(buf);
        }
        buf.len()
    }
}
