// 录制用调试场景（仅开发版 Debug 构建）：scene "console-tidy"
//
// 目的：为宣传短片提供「干净的实机整理动画」素材 —— 不依赖本机已安装 App，不写配置；
// 画面由真实 AppDock 渲染管线 + 真实 layout_tidy 动画（真实 TIDY_* 节奏、真实小坞头像帧与气泡）生成。
//
// 用法（开发版）：
//   appdock-desktop --scene console-tidy --size 1920x1080 --scale 1 --fps 60 --duration 8 --video out.mp4
fn scene_console_tidy(s: &mut AppState) {
    use appdock_ui::console::{DeskItem, DeskItemKind, GridSize, GridSlot};
    prime_console(s);
    if !appdock_core::profile::is_dev() {
        return;
    }
    // 清空桌面成确定性的演示状态（仅内存）。
    s.console.items.clear();
    s.console.clear_slots();
    s.console.pinned_apps.clear();
    s.console.page = 0;
    s.console.grid_size = GridSize::Small;

    // 6 张同款「系统功能」卡（2×2，真实桌面组件），放在小网格 2 行 × 列的乱序槽位。
    let mut items: Vec<DeskItem> = Vec::new();
    for id in 0..6u64 {
        items.push(DeskItem {
            id,
            kind: DeskItemKind::System,
            w: 2,
            h: 2,
        });
    }
    // 乱：0:(0,0) 1:(6,0) 2:(0,2) 3:(4,0) 4:(2,2) 5:(4,2)
    let messy: [(usize, usize); 6] = [(0, 0), (6, 0), (0, 2), (4, 0), (2, 2), (4, 2)];
    let mut slots = std::collections::HashMap::new();
    for (id, (col, row)) in items.iter().map(|i| i.id).zip(messy) {
        slots.insert(id, GridSlot { page: 0, col, row });
    }
    s.console.items = items;
    s.console.slots = slots;
    s.console.clamp_page();
    // 反转 items + 重新落位 → 触发一次真实整理动画（不挂调试撤销条，避免录进画面）。
    s.debug_play_layout_tidy();
}
