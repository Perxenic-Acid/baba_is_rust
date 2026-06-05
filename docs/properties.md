# 属性实现笔记

来源：

1. <https://babaiswiki.fandom.com/wiki/PUSH>
2. <https://babaiswiki.fandom.com/wiki/SHIFT>
3. <https://babaiswiki.fandom.com/wiki/SWAP>
4. <https://babaiswiki.fandom.com/wiki/WORD>
5. <https://babaiswiki.fandom.com/wiki/TEXT>
6. <https://babaiswiki.fandom.com/wiki/OPEN>
7. <https://babaiswiki.fandom.com/wiki/SHUT>
8. <https://babaiswiki.fandom.com/wiki/HAS>
9. <https://babaiswiki.fandom.com/wiki/MAKE>
10. <https://babaiswiki.fandom.com/wiki/NOT>
11. <https://babaiswiki.fandom.com/wiki/ON>
12. <https://babaiswiki.fandom.com/wiki/AND>

本文记录项目内当前实现边界，不逐字复刻 wiki。

## PUSH

语义概要：

1. 具有 `Push` 的对象可被移动对象推动。
2. 被推动对象会沿推动方向移动。
3. 被推动对象会转向推动方向。
4. 如果推动链末端无法移动，则整次推动被阻挡。

当前实现：

1. 支持递归推动链。
2. 支持推动文本对象，因为固有规则 `Text Is Push` 恒定成立。
3. 支持推动对象转向。
4. 支持推动链被边界或 `Stop` 阻挡。

暂未实现：

1. 完整移动碰撞响应顺序里的 `WEAK/EAT`、`PULL` 等。
2. 对象实例优先级。
3. 同一 turn 中多移动来源的完整冲突处理。

## SHIFT

语义概要：

1. 具有 `Shift` 的对象会把同格其它对象沿自身朝向移动。
2. 被 Shift 移动的对象会按移动方向转向。
3. 原游戏还会考虑 `Float`、对象优先级、结算阶段和多重 Shift 等细节。

当前实现：

1. 支持同格对象被 `Shift` 对象按其朝向移动。
2. `Shift` 子阶段开始时先收集本阶段要移动的对象列表，刚被 Shift 到 Belt 上的对象不会在同一子阶段再次移动。
3. 同一 `Shift` 子阶段中的主动移动对象不会互相作为被动 `Push` / `Stop` 障碍；这允许两个被 Shift 推向同一格的文本块立即重合。
4. `draw!` 支持方向前缀：`^Belt`、`vBelt`、`<Belt`、`>Belt`。

暂未实现：

1. `Float` 匹配。
2. 完整对象优先级。
3. 多个 `Shift` 对象叠放时的精确结算顺序。
4. 与完整 order-of-operations 的阶段对齐。

## SINK

语义概要：

1. 具有 `Sink` 的对象与其它对象同格时，会销毁同格对象。
2. `Sink` 对象自身也会被销毁。
3. 单独存在的 `Sink` 对象不会因为只有自己在格子里而销毁。

当前实现：

1. 移动和 `Shift` 之后执行基础 `Sink` 结算。
2. 任意格子只要同时包含至少两个对象，并且其中至少一个具有 `Sink`，就清空整格。
3. `Sink` 结算早于 `Defeat` 和 `Win`。

暂未实现：

1. `Float` 层匹配。
2. 与其它删除类属性的完整官方顺序细节。
3. `HAS` 生成物。

## DEFEAT

语义概要：

1. 具有 `Defeat` 的对象会销毁同格的 `You` 对象。
2. `Defeat` 对象自身保留。

当前实现：

1. `Sink` 之后执行基础 `Defeat` 结算。
2. 某格存在任意 `Defeat` 对象时，删除该格所有当前具有 `You` 的对象。
3. 删除后重新解析规则，再判定 `Win` 和无 `You` 失败。

暂未实现：

1. `Float` 层匹配。
2. `HAS` 生成物。
3. 与完整官方结算阶段的所有边缘情况。

## OPEN / SHUT

语义概要：

1. 具有 `Open` 的对象与具有 `Shut` 的对象相撞或重合时，两者销毁。
2. 移动碰撞中的 `Open/Shut` 判定早于 `Swap`、`Push/Pull` 和 `Stop`。
3. 常规对象结算中也会处理已经同格的 `Open/Shut`。

当前实现：

1. 支持主动移动对象撞上反属性对象时立即删除双方。
2. 支持被推动对象撞上反属性对象时立即删除双方。
3. 支持移动与 `Shift` 后同格的 `Open/Shut` 在 `Defeat` 后、`Win` 前结算删除。
4. 暂不实现 `Has` 生成物。

暂未实现：

1. `Float` 层匹配。
2. 与 `Weak/Eat`、`Pull`、`Has` 的完整官方交互。
3. 对象实例优先级。

## X IS Y 对象转换

语义概要：

1. `Is` 两侧均为名词时，左侧名词对应的对象会变成右侧名词对应的对象。
2. 一个对象可以同时变成多个不同对象，例如同时存在 `Baba Is Flag` 和 `Baba Is Wall`。
3. `X Is X` 会阻止 `X` 发生其它对象转换。
4. `Rock Is Text` 这类规则会把对象转换为对应文本块，例如 `Rock` 变为 `text_Rock`。

当前实现：

1. 在主移动和 `Shift` 之后、`Sink` / `Defeat` / `Open-Shut` / `Win` 之前执行基础对象转换。
2. 转换后会重新解析规则，再进入后续结算。
3. 支持普通名词和 `Text` 名词类：`Text Is Baba` 会把文本块转换为 `Baba`，`Baba Is Text` 会把 `Baba` 转换为 `text_Baba`。
4. 同一目标的重复规则暂按一次转换处理；不同目标会生成多个对象。

暂未实现：

1. `All`、`Empty`、`Level`、`Not`、`Write`、`Revert` 等相关转换。
2. 对象实例优先级和官方细节中的所有边缘顺序。
3. 转换销毁触发的 `Has` 生成物。

## LEVEL

语义概要：

1. `Level Is Stop` 是固有规则。
2. `Level Is SomeNoun` 会让当前关卡对象在父级地图中变成 `SomeNoun`。
3. 原游戏中变形后的关卡对象仍然是可进入的关卡入口。

当前实现：

1. `text_Level` 解析为名词 `Level`，不是属性宾词。
2. 保留固有规则 `Level Is Stop`。
3. 当子关卡内出现基础 `Level Is Noun` 时，退出到进入该关卡的父级关卡，并把父级关卡中的入口图标替换为目标名词。
4. 替换后的图标仍通过运行时元数据指向原关卡，因此 `Cursor` 仍可进入。

暂未实现：

1. 多父级入口的完整持久化模型。
2. `Level Is Text/All/Empty/Not` 等更复杂官方细节。
3. 关卡入口对象的稳定实例 ID。

## SELECT / PATH

语义概要：

1. `Cursor Is Select` 是固有规则。
2. `Select` 对象用于 Map 关卡选择入口，不走普通 `Push` / `Stop` 碰撞。
3. 本项目把 `Path` 建模为属性，并额外约定固有规则 `Line Is Path`。

当前实现：

1. `Cursor` 通过固有规则获得 `Select`。
2. `Select` 只会移动到含 `Path` 属性对象、实际 `Level` 对象或运行时关卡入口的格子。
3. Enter 作为确认键：在可进入关卡入口上进入关卡；子关卡胜利后按 Enter 返回父级。
4. `Line Is Not Path` 等显式否定规则可以禁用固有 `Line Is Path` 的效果。

暂未实现：

1. 原版 Map 上路径开放/关闭的全部细节。
2. 多个 `Select`、多个入口同格时的完整官方优先级。

## HAS

语义概要：

1. `X Has Y` 表示 `X` 被销毁时，在销毁位置生成 `Y`。
2. 重复的 `Has` 规则会生成多个对象。
3. `X Has Text` 会生成对应文本块，例如 `Baba Has Text` 生成 `text_Baba`。

当前实现：

1. 支持 `Sink`、`Defeat`、`Open/Shut` 同格删除和 `Open/Shut` 移动碰撞触发基础 `Has`。
2. 支持重复规则计数，例如两条 `Baba Has Flag` 会生成两个 `Flag`。
3. `Has` 目标只处理名词宾词；属性宾词规则会被记录但不产生效果。
4. `Open/Shut` 移动碰撞中，双方的 `Has` 生成物放在碰撞目标格。

暂未实现：

1. `Weak/Eat/Melt/Bonus` 等尚未实现删除来源上的 `Has`。
2. 生成物的完整官方优先级、层级和 `Float` 细节。
3. 生成物立即参与同一阶段后续删除的所有边缘规则。

## MAKE

语义概要：

1. `X Make Y` 表示 `X` 会在自身所在格生成 `Y`。
2. 如果同格已经有对应 `Y`，不会重复生成。
3. `X Make Text` 会生成对应文本块，例如 `Baba Make Text` 生成 `text_Baba`。

当前实现：

1. 在 `Open/Shut` 后、`Win` 前执行基础 `Make`。
2. 使用阶段开始时的对象列表，避免刚生成的对象在同一 `Make` 阶段继续生成。
3. 目标只处理名词宾词；属性宾词规则会被记录但不产生效果。

暂未实现：

1. `Float`、对象实例优先级和官方完整结算边缘。
2. `Empty/All/Level/Not` 等尚未建模词汇。

## SWAP

语义概要：

1. 对象移动到具有 `Swap` 的对象上时，二者交换位置。
2. 具有 `Swap` 的对象主动移动到其它对象上时，也与目标对象交换位置。
3. 交换不会让被交换对象转向。
4. 具有 `Swap` 的对象不会再按普通 `Push` / `Stop` 固体逻辑处理。

当前实现：

1. 支持 `You` 移动和 `Shift` 移动触发基础 `Swap`。
2. 非 `Swap` 对象进入 `Swap` 对象所在格时，会把该格所有 `Swap` 对象换回原格。
3. `Swap` 对象主动进入有对象的格子时，会把目标格所有对象换回原格。
4. 目标对象保留原朝向，主动移动对象按移动方向转向。

暂未实现：

1. `Float` 层匹配。
2. 多个同 turn 移动源的完整官方优先级。
3. 与 `Pull`、`Weak`、`Has` 等尚未实现属性的完整交互。

## 词汇建模

当前规则解析区分：

1. 主词：只能是名词。
2. 谓词：当前支持 `Is`、`Has` 和 `Make`。
3. 宾词：可以是名词或属性。
4. 状词：当前支持 `Not`。
5. 介词/条件谓词：当前支持 `On`。
6. 连接词：当前支持 `And`。

`Not` 当前实现：

1. 连续 `Not` 按奇偶计数；偶数个 `Not` 等价于没有 `Not`。
2. 支持主词前置否定，例如 `Not Baba Is Win`。
3. 支持宾词前置否定，例如 `Baba Is Not Win`，会抵消同上下文中的正向属性。
4. 支持条件谓词否定和条件目标否定，例如 `Not On Flag` 与 `On Not Wall`。

`On` 当前实现：

1. 支持作为主词后的条件，例如 `Baba On Rock Is Win`。
2. 条件按对象当前位置判定，并在属性查询和当前已有结算路径中生效。
3. `On` 判定不把规则作用对象自身计入目标对象。

`And` 当前实现：

1. 支持主词侧展开，例如 `Baba And Flag Is You`。
2. 支持宾词侧展开，例如 `Baba Is You And Win`。
3. 支持同一链中切换谓词，例如 `Baba Make Rock And Flag And Has Wall And Ice And Is You And Not Win`。

未定义词汇默认作为普通名词插入 `ObjectTable`，与 `Baba`、`Flag`、`Wall` 等一致。已知属性词，例如 `Push`、`Stop`、`Shift`、`Open`、`Shut`、`Swap`、`Word`，在宾词位置会解析为属性。

`text_` 前缀按层级解析，每次只剥一层：

1. `text_Text` 解析为名词 `Text`，即所有文本对象。
2. `text_text_Is` 解析为名词 `text_Is`，即 `text_Is` 这一种文本对象。
3. `draw!` 宏里的 `ttIs` 会展开成 `text_text_Is`，`tttFlag` 会展开成 `text_text_text_Flag`。

`Word` 当前实现：

1. 具有 `Word` 的普通对象会把自身当作对应文字参与规则解析，例如 `Flag Is Word` 后，`Flag` 本体可作为 `text_Flag`。
2. `Word` 参与不动点解析，可以支持 `Flag Is Word` 推导出后续由 `Flag` 本体组成的规则。
3. `Text Is Word` 会被记录为规则，但不会让所有文本对象额外获得 `Word` 效果；文本对象仍只按其固有 `text_` 层级解析。
