# baba_is_rust 工作计划

本文档是接下来开发的入口。它记录当前项目约束、真实进度、近期任务和验收标准；不再保存大段代码草稿，具体实现以 `src/` 下源码为准。

## 项目目标

用 Rust 实现一个 Baba Is You 风格的谜题模拟器，分阶段支持：

1. 从棋盘推导当前规则。
2. 根据规则执行一步移动模拟。
3. 枚举完整可达状态空间。
4. 输出或可视化状态图。

当前优先级是先把“规则解析”做扎实，再进入移动和搜索。

结算顺序参考见：

```text
docs/order_of_operations.md
```

属性实现参考见：

```text
docs/properties.md
```

## 当前目录

```text
src/
  lib.rs
  main.rs
  board/
    board.rs
    mod.rs
  grammary/
    grammary.rs
    mod.rs
  object/
    object.rs
    mod.rs
  simulation/
    simulation.rs
    mod.rs
```

`grammary` 是当前规则解析模块名。名字可以后续统一改成 `grammar`，但现在不把重命名作为阻塞项。

## 建模原则

### 棋盘只保存 ObjectId

棋盘格子使用：

```rust
Cell {
    objects: Vec<ObjectId>,
}
```

实物对象、文本对象都只是对象实例。棋盘状态不保存规则属性，规则必须从当前棋盘动态推导。

### ObjectTable 只保存静态对象定义

`Object` 只保存对象名，`ObjectTable` 负责名字和 `ObjectId` 的映射。

不要把 `Flag Is Win`、`Baba Is You`、`Text Is Push` 这类动态规则写回 `Object`。这些都属于 `Rules` 的推导结果。

### 规则必须保留谓词和重复计数

不要把规则简化成“主语拥有某属性”的二元关系。`Is` 不是唯一谓词，规则结构必须显式保留谓词位置。

当前已实现的规则形态是：

```text
Noun Predicate Property
```

目前只有 `Predicate::Is`。后续新增其它谓词时，不能把它们塞进 `Is` 的属性规则里。

`Rules` 也必须保留重复规则计数。某些宾词或后续语义可能需要知道同一条规则出现了几次；当前 `You`、`Win`、`Push` 查询仍按 `count > 0` 处理。

### 文本对象只去掉一个 text_ 前缀

规则解析时，只有对象名以 `text_` 开头才具有固有文字含义，并且只去掉最前面的一个前缀：

```text
text_Flag      -> Flag
text_Is        -> Is
text_Win       -> Win
text_text_Flag -> text_Flag
```

不要递归剥离 `text_`。

### Word 是动态属性，需要不动点解析

`Word` 允许对象本体作为文字参与规则解析。例如：

```text
text_Flag text_Is text_Word
Flag      text_Is text_Win
```

第一轮推出 `Flag Is Word`，下一轮 `Flag` 本体可被当作文字，继续推出 `Flag Is Win`。

规则解析必须迭代到不再出现新规则为止。

### 棋盘状态必须规范化

用于比较、哈希、BFS 入队前，每个格子的 `objects` 必须排序：

```rust
board.canonicalize();
```

否则同一状态可能因为对象顺序不同被视为多个状态。

### 固有规则

Baba Is You 原版固有规则有且仅有：

```text
Text Is Push
Level Is Stop
Cursor Is Select
```

本项目额外约定：

```text
Line Is Path
```

当前这些固有规则均已接入。`Line Is Path` 是为 Map/Line 关卡选择和后续动态路径修改预留的扩展。

## 当前状态

截至本次整理：

1. `object/object.rs` 已包含 `ObjectId`、`Property`、`ObjectClass`、`Noun`、`Word`、`ObjectTable`、`Rules` 和默认对象表。
2. `board/board.rs` 已包含 `Cell`、`Board`、坐标访问、添加对象、删除对象和规范化。
3. `grammar/grammar.rs` 已实现 `derive_rules(board, table) -> Rules` 的不动点扫描逻辑，并内置当前固有规则。
4. `simulation/simulation.rs` 已实现五种控制输入：上、下、左、右、等待。
5. 当前模拟已支持 `You` 对象移动、`Win` 重叠胜利、无 `You` 时失败。
6. `SettlementPhase` 已为后续移动判定、死亡判定、胜利判定等结算阶段预留扩展点。
7. `main.rs` 已提供最小控制台 UI，可输入方向或等待并刷新显示，同时实时显示已解析规则集。
8. `draw!` 宏已提供最小关卡绘制 DSL，支持 `tBaba` 文本简写、横向填充和纵向填充。
9. `src/lib.rs` 已接入核心模块，三个 `mod.rs` 已统一 `pub use`。
10. `cargo check` 和 `cargo test` 当前通过。

## 下一步：第一阶段

目标：让最小规则解析场景真正编译、运行并被测试覆盖。

状态：已完成。

### 要做

1. 整理模块导出：
   - `board/mod.rs` 暴露 `Board`、`Cell`。
   - `object/mod.rs` 暴露 `ObjectId`、`ObjectTable`、`Property`、`Rules` 等核心类型。
   - `grammary/mod.rs` 暴露 `derive_rules`。
2. 接入 `grammary`：
   - 在 crate 根部声明 `mod grammary;`。
   - 修正模块引用路径，避免外部代码必须写 `crate::object::object::ObjectId`。
3. 增加最小验证：
   - 优先写单元测试或集成测试。
   - `main.rs` 可以保持很薄，不把核心验证只放在 `main` 里。
4. 验证 `Word` 不动点：

```text
text_Flag text_Is text_Word
Flag      text_Is text_Win
```

最终必须推出：

```text
Flag Is Word
Flag Is Win
```

### 验收标准

1. `cargo check` 通过，并且 `grammary` 被实际编译。
2. `cargo test` 通过。
3. 有测试覆盖 `text_` 只剥离一个前缀。
4. 有测试覆盖 `Word` 不动点推导。
5. 不把任何动态规则写入 `Object`。

## 第二阶段：移动模拟

目标：实现一步移动。

状态：已开始。当前支持 `You`、`Win`、等待、基础 `Push`、基础 `Stop`、基础 `Shift`、基础 `Sink`、基础 `Defeat`、基础 `Swap`、基础 `Has`、基础 `Make`，基础 `Not` / `On` / `And` 规则解析，Map 关卡、Cursor/Select 在 `Path` 或关卡入口上移动、Enter 进入关卡，以及基础 `Level Is Noun`；完整移动碰撞顺序、`Float`、更多死亡/生成结算仍未实现。

建议新增：

```text
src/simulation/
  mod.rs
  simulation.rs
  rule_effects.rs
```

核心接口暂定：

```rust
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

pub struct StepResult {
    pub board: Board,
    pub won: bool,
}

pub fn step(board: &Board, table: &ObjectTable, direction: Direction) -> StepResult;
```

第一版最终需要处理：

1. `You`
2. `Push`
3. `Stop`
4. `Win`
5. `Word`
6. `Swap`

移动流程：

```text
derive_rules(board)
找到所有 You 对象实例
按方向尝试移动
遇到 Push 递归推动
遇到 Stop 阻挡
移动后 canonicalize
重新 derive_rules
判断 You 与 Win 是否重叠
```

第二阶段验收：

1. `Baba Is You` 时 Baba 可移动。
2. `Wall Is Stop` 时 Baba 不能进入墙。已完成基础版本。
3. `Box Is Push` 时 Baba 可推动单个 Box。
4. 连续 Push 链能正确推动或被阻挡。已完成基础版本。
5. `Flag Is Win` 时 You 对象进入 Flag 所在格判定胜利。

## 第三阶段：状态空间搜索

目标：从初始棋盘 BFS 枚举可达状态。

建议新增：

```text
src/explore/
  mod.rs
  explore.rs
```

核心结构暂定：

```rust
pub struct StateGraph {
    pub states: Vec<Board>,
    pub edges: Vec<Edge>,
}

pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub direction: Direction,
}
```

搜索使用：

```rust
HashMap<Board, usize>
VecDeque<Board>
```

第三阶段验收：

1. 相同棋盘状态不会重复入图。
2. 所有边记录方向。
3. 可配置最大状态数，避免无界搜索。
4. 能标记或返回胜利状态。

## 第四阶段：可视化与输出

目标：把状态图导出成便于检查的格式。

状态：已先做最小控制台 UI，方便手动检查规则和移动行为；图导出仍未开始。

优先级从低到高：

1. 先输出调试文本。已完成最小版本。
2. 再导出 DOT / Graphviz。
3. 最后再考虑交互式可视化。

## 暂缓事项

以下内容先不做，除非前面阶段已经稳定：

1. 重命名 `grammary` 为 `grammar`。
2. 复杂 Baba 语法，例如 `And`、`Not`、对象变换 `Baba Is Flag`。
3. 多关卡文件格式。
4. UI 或图形渲染。
5. 固有规则 `Level Is Stop` 和 `Cursor Is Select`。

## 工作规则

1. 每个阶段先补测试，再扩展行为。
2. 小步提交：规则解析、移动、搜索、可视化分开处理。
3. 公共 API 变更后立即跑 `cargo check` 和 `cargo test`。
4. 不做和当前阶段无关的大重构。
5. `Rules` 始终是从 `Board + ObjectTable` 推导出的临时结果。
6. `Rules` 必须显式保存谓词和重复规则计数，不能默认省略 `Is` 或去重。
