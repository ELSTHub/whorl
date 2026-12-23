/**
 * 05-webrtc.js — WebRTC 泄漏屏蔽骨架（可 node 运行）
 *
 * WebRTC 泄漏的三条路径：
 *   1) host candidate  -> 暴露内网 IP（192.168.x.x / 10.x.x.x）
 *   2) srflx candidate -> 暴露公网 IP（STUN 打洞拿到）
 *   3) mDNS candidate  -> xxx.local（Chrome 默认隐藏 host IP，但会露 mDNS 名）
 *
 * 三层防御（本文件全给）：
 *   L1 启动参数：--force-webrtc-ip-handling-policy=disable_non_proxied_udp
 *                （= fingerprint-chromium 默认行为，用 --disable-non-proxied-udp 控）
 *   L2 JS 层：重写 RTCPeerConnection，过滤/改写 onicecandidate 里的 candidate 字符串
 *   L3 代理对齐：让泄漏出来的 IP == 代理出口 IP（见 06-proxy.js）
 *
 * 注意：只过滤不伪造，是最稳的（伪造 candidate 结构容易被 SDP 一致性检查抓）。
 *      这里默认「只保留 host 类型的私有 IP 并替换成指定 IP」，可配 mode。
 *
 * 用法: require('./05-webrtc.js').build({ publicIp:'1.2.3.4', mode:'strip'|'rewrite' })
 */
'use strict';

/**
 * @param {{publicIp?:string, mode?:'strip'|'rewrite'|'block', mode6?:string}} cfg
 * @returns {string}
 */
function build(cfg) {
  const c = cfg || {};
  const publicIp = c.publicIp || '0.0.0.0';
  const mode = c.mode || 'strip'; // strip=删掉泄漏候选; rewrite=改写成 publicIp; block=整个禁掉
  return `(function(){
  var PUBLIC_IP = ${JSON.stringify(publicIp)};
  var MODE = ${JSON.stringify(mode)};

  var RTC = window.RTCPeerConnection || window.webkitRTCPeerConnection;
  if (!RTC) return;

  if (MODE === 'block') {
    // 最激进：直接把 RTCPeerConnection 变成不可用（部分站点会因此报错，谨慎）
    window.RTCPeerConnection = function () { throw new Error('Not supported'); };
    return;
  }

  // 判断是否是需要过滤的候选：含私有/保留地址或 mDNS
  function isLeaky(cand) {
    if (!cand) return true;
    var s = String(cand);
    // mDNS (.local) 一律清
    if (/\\.local\\b/i.test(s)) return true;
    // 私有网段
    if (/\\b(10\\.\\d+\\.\\d+\\.\\d+|192\\.168\\.\\d+\\.\\d+|172\\.(1[6-9]|2\\d|3[01])\\.\\d+\\.\\d+)\\b/.test(s)) return true;
    // 链路本地 / 环回
    if (/\\b(169\\.254\\.\\d+\\.\\d+|127\\.0\\.0\\.1)\\b/.test(s)) return true;
    // IPv6 ULA / 链路本地
    if (/\\b(fc[0-9a-f]{2}:|fd[0-9a-f]{2}:|fe80:)/i.test(s)) return true;
    return false;
  }

  function fixCandidate(cand) {
    if (!cand) return cand;
    var s = String(cand);
    if (MODE === 'rewrite' && isLeaky(s)) {
      // 把 candidate 里的 IP 字段替换成代理出口 IP
      // candidate 格式: candidate:foundation component transport priority ip port typ ...
      var parts = s.split(' ');
      for (var i = 0; i < parts.length; i++) {
        var p = parts[i];
        // 简单判断：IPv4 字面量或 mDNS 名
        if (/^(\\d{1,3}\\.){3}\\d{1,3}$/.test(p) || /\\.local$/i.test(p)) {
          parts[i] = PUBLIC_IP;
          break;
        }
      }
      return parts.join(' ');
    }
    return s;
  }

  // 包装构造函数：拦截所有候选
  var NativeRTC = RTC;
  function PatchedRTC(config, constraints) {
    var pc = new NativeRTC(config, constraints);
    try {
      // 拦截 onicecandidate 属性赋值
      var _onice = null;
      Object.defineProperty(pc, 'onicecandidate', {
        configurable: true,
        get: function () { return _onice; },
        set: function (fn) {
          if (typeof fn !== 'function') { _onice = fn; return; }
          _onice = function (ev) {
            try {
              if (ev && ev.candidate) {
                var cd = ev.candidate.candidate;
                if (MODE === 'strip' && isLeaky(cd)) {
                  return; // 吞掉这条泄漏候选
                }
                if (MODE === 'rewrite') {
                  var fixed = fixCandidate(cd);
                  if (fixed !== cd) {
                    // 造一个同结构的新事件（candidate 字符串替换）
                    Object.defineProperty(ev.candidate, 'candidate', {
                      configurable: true, get: function () { return fixed; }
                    });
                  }
                }
              }
            } catch (e) {}
            return fn.call(this, ev);
          };
        },
      });

      // 拦截 addEventListener('icecandidate')
      var _add = pc.addEventListener;
      pc.addEventListener = function (type, listener, opts) {
        if (type === 'icecandidate' && typeof listener === 'function') {
          var wrapped = function (ev) {
            try {
              if (ev && ev.candidate && MODE === 'strip' && isLeaky(ev.candidate.candidate)) return;
            } catch (e) {}
            return listener.call(this, ev);
          };
          return _add.call(this, type, wrapped, opts);
        }
        return _add.apply(this, arguments);
      };
    } catch (e) {}
    return pc;
  }
  // 继承原型 + 保留静态方法
  PatchedRTC.prototype = NativeRTC.prototype;
  Object.keys(NativeRTC).forEach(function (k) { try { PatchedRTC[k] = NativeRTC[k]; } catch (e) {} });
  try {
    Object.defineProperty(PatchedRTC, 'name', { value: 'RTCPeerConnection' });
  } catch (e) {}

  window.RTCPeerConnection = PatchedRTC;
  if (window.webkitRTCPeerConnection) window.webkitRTCPeerConnection = PatchedRTC;
})();`;
}

module.exports = { build };

if (require.main === module) {
  console.log('[05-webrtc] strip mode:', build({ mode: 'strip' }).length, 'bytes');
  console.log('[05-webrtc] rewrite mode:', build({ mode: 'rewrite', publicIp: '203.0.113.9' }).length, 'bytes');
  console.log(build({ mode: 'strip' }).slice(0, 340) + '\n...');
}
