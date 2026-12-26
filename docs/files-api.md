# 文件管理器本机接口

在安装目录用 PowerShell 7 调用。每次返回一行 UTF-8 JSON。也可以把请求从标准输入交给 `--api -`。

```powershell
& .\desktop-files.exe --api '{"v":1,"cmd":"state","selection":false}'
& .\desktop-files.exe --api '{"v":1,"cmd":"commands"}'
& .\desktop-files.exe --api '{"v":1,"cmd":"run","id":"view.split"}'
@{ v=1;cmd="open";path=$env:USERPROFILE;new_tab=$true;select=@("Downloads") } |
    ConvertTo-Json -Compress | & .\desktop-files.exe --api -
```

| 命令 | 参数和行为 |
| --- | --- |
| state | 按窗口、标签、窗格返回 windows、tabs、panes，每层用 active 指示当前项目。hwnd 为十六进制字符串，window_id 为数值。location.kind 表示位置类型。selection 按列表顺序返回当前选择，单窗格最多 4096 项，超过时 truncated 为 true。传 selection=false 可省略选区。没有窗口时列表为空。 |
| open | path 指向文件夹、文件、压缩包内的文件夹或已连上的服务器。文件会在上级目录中选中，在压缩包名后加路径分隔符可进入包内。select 指定名称数组，new_tab 控制是否新建标签。命令行支持相对路径。 |
| run | id 从 commands 中选取，支持新标签、切换查看方式、导航、选择和搜索等操作。不接受删除、改名、写入和任意程序调用。open 和 run 在文件管理器未运行时先启动它。 |
| commands | 返回可用的 id 和名称。 |
| search | query 为查询，limit 默认为 50，最多 1000。scope 支持 computer。可另给 root 指定一个本机目录。根据 incomplete 判断有无未完成的检索。 |

请求版本为 1。失败时命令行退出码为 1，error.code 表示错误类型，error.message 为说明。请求上限为 128 KiB，响应上限为 4 MiB。

## 可选窗口消息

在文件管理器「设置 → Windows 集成 → 本机自动化」中启用。默认关闭。开启后允许能向该窗口发送消息的本机应用查看路径和选择、发起导航或执行允许的界面命令。只在需要启动器、文件对话框等工具联动时启用。

发送 `WM_COPYDATA` 至文件窗口，标记为 `0x454B5241`，载荷是 UTF-8 请求。如果提供调用方的窗口句柄，结果以相同标记发回。state 使用上一次绘制后的快照，open、run 的成功答复表示已排队，目标位置的访问结果随后显示在窗口里。窗口消息不支持网络共享跳转和 search。命令行可执行完整的位置检查并返回错误。服务器登录必须通过文件窗口完成，地址不能包含口令。
