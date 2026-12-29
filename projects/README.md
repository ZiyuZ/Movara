# 本地工程

在这里为自己的工程各建一个文件夹。Git 默认忽略这些文件夹。公共示例仍放在 `assets/maps/` 和 `assets/scenes/`，线上演示只使用发布清单中的示例。

## 打开工程

假设工程叫 RiverPark，选择下面任一种方式。

- 收到资源包时，将文件放到 `projects/RiverPark/RiverPark.movara.zip`。也可直接在工作台「打开文件」中选取 ZIP，按需导入静态场景或交通。
- 自己制作场景时，将工程文档放到 `projects/RiverPark/RiverPark.movara.json`。只有路网时也可放置 `RiverPark.xodr`。

从仓库根目录运行 `just preview`，浏览器和命令行即可共用一个服务进程。打开[本地工作台](http://127.0.0.1:8765/)的「本地工程」，或直接进入 [RiverPark](http://127.0.0.1:8765/?local=RiverPark)。新放入的文件夹在重新聚焦窗口或刷新页面后显示。工程文档、XODR 和 ZIP 同时存在时按此顺序选择入口。

使用 `just preview 5299` 可指定端口，此时在命令行设置 `export MOVARA_SERVER=http://127.0.0.1:5299` 即可连接同一个服务。需要热更新时可用 [`just` 开发模式](../docs/zh/development.md)。

开始试驾或演示时，可以在工程链接上指定一个机位或一条驾驶路线。使用文档中的完整名称，允许中文。用 `URLSearchParams` 生成链接可正确处理空格和加号。

- `?local=RiverPark&view=West%20bridge` 在 West bridge 机位打开仿真。
- `?local=RiverPark&view=River%20crossing` 播放名为 River crossing 的[演示脚本](../docs/zh/frontend.md#镜头演示)。
- `?local=RiverPark&route=Riverside` 在 Riverside 路线起点打开一个暂停的会话，点「接管出发」后开始驾驶。

每次只传一个名称。改名或重名时，工作台会提示并回到默认入口。链接只对已有的本地工程或示例生效。使用 `?session=…` 则加入现有会话。

## 文件布局

文件夹名是工程标识。主文件和三维资源沿用此标识。其余文件按需添加。

```text
projects/RiverPark/
  RiverPark.movara.json
  RiverPark.xodr
  catalog.json
  scenes/
    RiverPark.glb
    RiverPark.ortho.json
    RiverPark/
      tile_0_0.glb
      aerial.webp
  vehicles/
    D1.glb
    detail/
      D1.glb
  scripts/
  docs/
  dist/
```

可选的 `catalog.json` 用于显示工程名称和说明，最大 8 KiB。省略时使用文件夹名。

```json
{"title":"滨河公园","description":"沿河道路与公交接驳"}
```

## 打包与备份

可在 `vehicles/` 中覆盖内置车型。近景版放在 `vehicles/detail/`，文件名、车体尺寸、车轴和门铰链需与普通版一致。每对模型来自同一个目录。若只提供普通版，近景也保留它的涂装。无普通版的近景文件会被忽略。

带近景车模的完整工程包使用 v2。导入窗口分别列出车型和近景版数量。无近景车模时仍写出 v1。工作台和命令行可以打开两个版本。

工程使用专用的限速、停车或让行牌面时，可把[标志图案嵌入 GLB](../docs/zh/frontend.md#工程标志牌与信息屏)，随静态场景一起分发。

以下命令从仓库根目录执行。前两条使用运行中的本地服务。打包可独立执行，默认生成 `projects/RiverPark/RiverPark.movara.zip`。纯路网项目可省略 `--require-scene`。

```bash
movara project local
movara project open projects/RiverPark
movara project pack projects/RiverPark --require-scene
```

打包读取磁盘上的文档、模型引用的分块、底图和所需车型。编辑中的未保存修改可在工作台直接导出。脚本、笔记、截图和测试数据留在工程目录。应另行备份整个目录，尤其是在清理工作区或删除本地仓库前。详见[工程与分发命令](../docs/zh/cli.md#本地工程目录)。

「本地」指运行服务的机器。与他人共享服务时，对方也能看到工程列表并打开工程。
