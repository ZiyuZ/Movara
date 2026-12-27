# 在线命令行 movara

`movara` 连接正在运行的 [Movara 服务](platform.md)。终端、脚本和浏览器共享工程与会话。只有 `view` 操作需要在线浏览器，截图取自指定标签页的实际画布。

## 开始使用

在仓库根目录运行 `just`，打开 <http://127.0.0.1:5173/>。另开终端运行 `cargo movara status` 或 `just movara status`。下文示例用 Bash 函数直接调用本地二进制。

```bash
cargo build --locked -p movara-cli
movara() { .cache/target/debug/movara "$@"; }
movara status
movara view clients
```

- 服务地址依次取 `--server URL`、`MOVARA_SERVER`、`http://127.0.0.1:8765`。地址使用 HTTP 服务根路径。
- `--json` 输出单行 JSON。查询默认使用单行 JSON。失败信息写到标准错误，退出码非零。子命令支持 `--help`。
- 单工程或单会话自动选中。存在多个目标时用 `--project UUID` 或 `--session UUID` 明确指定。视口默认选最近活跃的聚焦窗口，可用 `--client UUID` 指定。
- 道路与交通写入自动读取当前版本。基于先前查询结果做修改时传入 `--revision N` 和交通版本 `--version N`，后者也可传完整的 `TrafficVersion` JSON。遇到 409 应重新读取状态并复核修改。
- 空间坐标采用世界坐标系，Z 轴向上，长度单位为米，时间单位为秒，速度单位为米每秒。道路左右方向沿参考线起点到终点判断。

## 从空白工程到截图

示例使用空工作区和 Bash，借助 Python 读取返回的标识。每条道路命令提交后，工作台经工作区通道收到修订通知。运行中的会话保留创建时的路网。

```bash
project=$(movara project new Live | python3 -c 'import json,sys; print(json.load(sys.stdin)["project_id"])')
movara view open-project "$project"
movara road draw --from -120,0 --to 120,0 --lanes 2:2 --crossing
movara road draw --from 0,-120 --to 0,120 --lanes 2:2 --crossing
movara road draw --from 170,-95 --via 205,0 --to 170,95
movara query roads --fields id,name,length
movara road cycleways --road 1 --left 1.9 --right 2 --bike-guardrail true
movara road elevation --road 1 --points 0:0:0,240:0:0
movara query junctions --fields id,center,signalized
movara road junction --id auto:1+2 --control signal
movara view camera --preset fit
movara view capture --out map.png
movara traffic get
movara traffic preview --from 1:-1 --to 1@1:-1
movara traffic flow-add --from 1:-1 --to 1@1:-1 --rate 700
movara traffic weather --preset rain
session=$(movara sim start | python3 -c 'import json,sys; print(json.load(sys.stdin)["session_id"])')
movara view open-session "$session"
movara sim step --count 15
movara query entities --kind vehicle --fields id,speed,pose
movara query wait-chain --entity 1
movara query events --fields id,trigger,action
movara drive take --entity 2
movara drive control --throttle 0.5 --signal left --steps 5
movara drive handback
movara view projection 3d
movara view camera --eye 48,-56,43 --target 0,0,0
movara view capture --timeout-ms 90000 --out intersection.png
```

## 命令速查

用 `movara --help` 查看命令组。逐级追加 `--help` 可查看操作、参数与默认值，例如 `movara road draw --help`。

### 工程与道路

`open` 默认读取服务端路径，`--upload` 从客户端上传工程 JSON 或 XODR。纵断面的首尾桩号须覆盖全路。路口控制使用 `query junctions` 的字符串 ID，让行道路用 `--road` 指定。`edit` 和 `review-lanes` 读取 [布局命令](../../app/src/generated/LayoutEdit.ts) 数组。预览只编译候选工程。

### 交通方案与安全实验

车流、模型、天气、骑行策略与配时命令接受 `--plan INDEX`，默认索引为 0。`get` 返回的入口和出口使用编译后的道路编号。多段道路可用 `ROAD:SECTION:LANE`，反向车道追加 `:opposite`。发车率单位为辆每小时。

- `traffic model` 支持 `native`、`idm`、`idm-cautious`、`idm-aggressive`、`krauss`、`gipps`、`carla-tm`。
- `traffic timing` 支持 `--green`、`--south-green`、`--west-green`、`--ns-left-green`、`--ew-left-green`、`--min-green`、`--yellow`、`--all-red`、`--offset`、`--right-on-red`、`--phasing`（含 `custom`）及 `--stages-file`。用 `traffic signal-cycle` 和 `traffic review-signals` 可离线检查指定路口周期与冲突。
- `traffic cycling` 支持预设 `--preset single-file|urban|peak` 及逐项骑行参数（`--count`、`--borrowing`、`--filtering`、`--companionship`、`--sidewalk`、`--red-gap` 等）。`traffic walk-preview` 预览行人路线。
- `study run` 调用 `/api/projects/{id}/safety-trial` 运行独立安全对照与参数扫描，返回 TTC、PET、DRAC、暴露时长、峰值制动与全场冲突对统计，可用 `--csv` 直接导出表格：

```bash
movara traffic cycling --preset peak --count 24
movara traffic signal-cycle --junction 0
movara study run --all-plans --duration 15 --csv trials.csv
movara study run --plan 0 --factor reaction-delay --from 0.4 --to 1.6 --levels 5 --repeat 2
```

### 会话与驾驶

`start` 默认锁步，步长 0.02 秒。信号控制使用 `query signals` 的数字编号。`yellow` 从自动绿灯推进到黄灯。`green` 可指定 `ns`、`ew`、`ns-left`、`ew-left` 或单进口 `north`、`south`、`east`、`west`。命令 JSON 采用 [Command](../../app/src/generated/Command.ts) 格式，例如 `movara sim command --json '"ClearHazards"'`。

驾驶输入在同一连接内生效。锁步模式默认推进一步，实时模式默认保持 250 毫秒。断开时服务端释放该连接最后持有的输入。`drive take` 可指定机动车、骑行者或行人的编号。交还时，机动车需对准车道，骑行者需回到顺向可骑行车道或人行道，行人需回到人行道或斑马线。

### 结构化查询与视口

`--fields id,name` 保留对象顶层字段。道路、路口、几何和实体查询支持 `--near X,Y --radius M`，默认半径 50 米。空间过滤使用平面点距或折线距离。`bridge` 按视口的高程条件筛选候选行车面。`--stopped` 取速度绝对值低于 0.2 米每秒的实体。

截图只含画布。默认等待路网、场景资源和过渡完成，`--no-wait` 抓取下一帧。`--timeout-ms` 默认 15000，最大 120000。标准输出包含路径、字节数、实际渲染后端、画布尺寸与相机坐标。没有在线视口时服务端返回 409。
