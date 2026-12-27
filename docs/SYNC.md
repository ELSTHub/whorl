# 加密归档备份与同步

## `.whorl` 备份文件

在「窗口管理」导出 `.whorl` 文件时，选定窗口并设置至少 8 个字符的口令。同一口令可在另一台运行 Whorl 的机器上导入文件。窗口配置随包保存，浏览数据按所选类型和窗口设置导出，代理及鉴权凭据可选择包含。

桌面版由本机 Rust 后端完成加密和解密，使用 Argon2id 派生密钥和 AES-256-GCM 保护内容。若把 Web 控制台接到远程 Whorl 后端，口令会交给该后端处理。

Cookie 通过受控浏览器会话读取和写入。过期项会跳过，失败项会计入导入报告。登录状态能否继续使用取决于站点是否接受恢复后的 Cookie。浏览器保存的密码由系统密钥保护，备份不会导出这些密码。

桌面界面导入时创建独立窗口。通过 API 的 `targetWindowId` 恢复已有窗口时需先关闭窗口。导入会在暂存副本上解包，Cookie 恢复完成后再保存窗口配置；无法自动恢复原目录时，错误会给出保留的恢复目录。

## 多设备同步

使用 `whorl sync` 手动同步从 Whorl 导出的 `.whorl` 文件。同步服务独立于桌面后端，只保存原始密文和版本关系。归档口令在本地导入、导出时使用。同步服务和客户端用另一枚随机的 `WHORL_SYNC_TOKEN` 鉴权。

## 启动服务

在服务进程的环境中设置 `WHORL_SYNC_TOKEN`。令牌可以用密码管理器生成，长度至少为 32 个可见 ASCII 字符。客户端通过独立安全渠道取得同一令牌。

```powershell
whorl sync serve --data-dir ./encrypted-sync
```

默认监听 `127.0.0.1:52802`。跨机器访问时，在服务主机配置 HTTPS 反向代理，转发到这个回环端口。在客户端设置 `WHORL_SYNC_URL` 为代理地址。客户端只允许 HTTPS 或本机回环 HTTP。

此版本的单个访问令牌可以访问服务中的所有集合。集合名称会写入路径，可用小写英文字母、数字和连字符。建议使用不含私密信息的名称。上传单个文件的上限为 512 MiB。版本会一直保留，请为服务目录预留空间并纳入备份。

## 上传和恢复

先在 Whorl 中导出加密归档，然后执行以下命令。

```powershell
$first = whorl sync push work ./profile.whorl | ConvertFrom-Json
whorl sync list work
$next = whorl sync push work ./profile-updated.whorl --parent $first.id | ConvertFrom-Json
whorl sync pull work $first.id ./profile-previous.whorl
```

将下载的文件导入本机 Whorl 即可恢复该版本。客户端会根据下载内容及其父版本校验版本 ID，然后写入本地文件。输出文件必须尚不存在。内容相同且父版本相同的上传会返回同一个版本 ID，可以安全重试。

`list` 返回所有版本及 `heads`。两台设备从同一父版本上传不同文件时，两份归档都会保留，`heads` 会列出两个分支。更新时用 `--parent` 标明本地修改所依据的版本。省略它会新建根版本。从旧版本恢复后，也可以用当前分支头作为父版本，把恢复包发布成新版本。
