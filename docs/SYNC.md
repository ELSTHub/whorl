# `.whorl` 备份与多设备同步

## 导出和导入 `.whorl` 文件

在「窗口管理」选中窗口后点「导出备份 (.whorl)」（列表上方也有「导入备份」入口），设置至少 8 个字符的口令并选择要打包的数据（配置、浏览数据类型、是否包含代理及鉴权凭据）。拿到同一个文件和口令就能在另一台机器上导入。导入会新建一个独立窗口，不会直接盖掉本机已有的同名窗口。

备份在本地由 Rust 后端加密和解密，算法是 Argon2id 派生密钥 + AES-256-GCM。如果 Web 控制台连的是另一台机器上的后端，口令会交给那台后端处理。

Cookie 通过受控浏览器会话导出和写入，过期项跳过，失败的条目会列在导入报告里。网站认不认恢复后的 Cookie 取决于站点自身策略。浏览器里保存的网站密码受系统密钥保护，备份不会导出。

通过 API 恢复已有窗口（传 `targetWindowId`）时要先关掉该窗口。导入会先解包到暂存目录，Cookie 写回成功后再保存窗口配置；中途失败时错误信息里会给出保留的恢复目录路径，方便手动处理。

## 多设备加密同步

`sync` 子命令用来在多设备之间搬运 `.whorl` 文件。同步服务只存原始密文和版本关系，解不开内容；解密的口令只在本地导入导出时用。服务用独立的 `WHORL_SYNC_TOKEN` 令牌鉴权，和本地 API Key 不是同一个。

下面命令以单独编译的 `whorl` 为例；用发布版统一可执行文件时在前面加 `CLI`（如 `Whorl.exe CLI sync ...`）。

### 启动同步服务

在服务进程环境里设置 `WHORL_SYNC_TOKEN`（至少 32 个可见 ASCII 字符，可用密码管理器生成）：

```powershell
$env:WHORL_SYNC_TOKEN = "<至少32位的随机令牌>"
whorl sync serve --data-dir ./encrypted-sync
```

默认监听 `127.0.0.1:52802`。要给其它机器访问，在服务器上套一层 HTTPS 反向代理转发到这个回环端口，客户端设 `WHORL_SYNC_URL` 为代理地址。客户端只允许 HTTPS 或本机回环 HTTP。

当前一个令牌就能访问服务里的所有集合，所以令牌不要泄露。集合名会出现在 URL 路径里，只允许小写字母、数字和连字符，建议用不含隐私含义的名字（如 `work`、`personal`）。单个上传文件上限 512 MiB。所有历史版本都会一直保留在磁盘上，记得给 `--data-dir` 留够空间并定期备份这个目录。

### 上传与恢复

先导出 `.whorl` 文件，再执行：

```powershell
$env:WHORL_SYNC_URL = "https://sync.example.com"
$first = whorl sync push work ./profile.whorl | ConvertFrom-Json
whorl sync list work
$next = whorl sync push work ./profile-updated.whorl --parent $first.id | ConvertFrom-Json
whorl sync pull work $first.id ./profile-previous.whorl
```

把下载回来的文件在 Whorl 里导入就恢复了对应版本。客户端会校验文件内容和父版本算出来的 ID，校验通过才写到本地文件，且目标文件必须还不存在。内容和父版本都没变的重复上传会返回同一个版本 ID，网络超时后直接重试是安全的。

`list` 返回全部版本和 `heads`（当前分支头）。两台设备基于同一个父版本各自上传不同内容时，两份都会保留，`heads` 里会出现两个分支，不会互相覆盖。平时更新用 `--parent` 指明基于哪个版本改的；省略 `--parent` 会新建一个独立的根版本。从旧版本恢复回来后，可以把当前分支头作为 `--parent` 再 push 一次，把恢复出的内容接回当前分支。
