
  // =========================================================
  // 9b) WebGPU：navigator.gpu + GPUAdapter.info（FEATURES #5）
  // =========================================================
  function patchWebGPU() {
    if (!HAS_DOM) return;
    var nav = G.navigator;
    if (!nav) return;
    var N = Object.getPrototypeOf(nav) || nav;

    var INFO = CFG.webGpuInfo || {};

    // 已经原生有 gpu 且我们不该改（Linux / 内核暴露了真 GPU）时一条都不打。
    // 这条判断很重要：在真有 WebGPU 的环境里叠加假实现，会让 info 与
    // adapter.features/limits 互相对不上，比不补更糟。
    if (!CFG.webGpuOn) return;

    function gpuFeatures() {
      // 与 Chrome 150 Windows 的真实 features 集合对齐（subset，少了反而可疑）。
      var arr = [
        'depth-clip-control', 'depth32float-stencil8', 'texture-compression-bc',
        'texture-compression-etc2', 'texture-compression-astc',
        'timestamp-query', 'indirect-first-instance', 'shader-f16',
        'rg11b10ufloat-renderable', 'bgra8unorm-storage', 'float32-filterable'
      ];
      var s;
      try { s = new Set(arr); } catch (e) { s = arr; }
      return s;
    }

    function gpuLimits() {
      // Chrome 150 的默认 limits（Windows / D3D11 后端）。数字必须成套：
      // maxTextureDimension2D < maxTextureDimension3D 这类关系错了会被交叉校验抓。
      return {
        maxTextureDimension1D: 8192,
        maxTextureDimension2D: 8192,
        maxTextureDimension3D: 2048,
        maxTextureArrayLayers: 256,
        maxBindGroups: 4,
        maxBindGroupsPlusVertexBuffers: 24,
        maxBindingsPerBindGroup: 640,
        maxDynamicUniformBuffersPerPipelineLayout: 8,
        maxDynamicStorageBuffersPerPipelineLayout: 4,
        maxSampledTexturesPerShaderStage: 16,
        maxSamplersPerShaderStage: 16,
        maxStorageBuffersPerShaderStage: 8,
        maxStorageTexturesPerShaderStage: 4,
        maxUniformBuffersPerShaderStage: 12,
        maxUniformBufferBindingSize: 65536,
        maxStorageBufferBindingSize: 134217728,
        minUniformBufferOffsetAlignment: 256,
        minStorageBufferOffsetAlignment: 256,
        maxVertexBuffers: 8,
        maxBufferSize: 268435456,
        maxVertexAttributes: 16,
        maxVertexBufferArrayStride: 2048,
        maxInterStageShaderComponents: 60,
        maxInterStageShaderVariables: 16,
        maxColorAttachments: 8,
        maxColorAttachmentBytesPerSample: 32,
        maxComputeWorkgroupStorageSize: 16384,
        maxComputeInvocationsPerWorkgroup: 256,
        maxComputeWorkgroupSizeX: 256,
        maxComputeWorkgroupSizeY: 256,
        maxComputeWorkgroupSizeZ: 64,
        maxComputeWorkgroupsPerDimension: 65535
      };
    }

    function makeAdapter() {
      // GPUAdapterInfo：四个字段都是 getter（原生是只读访问器，不是数据属性）。
      var info;
      var InfoCtor = (typeof GPUAdapterInfo !== 'undefined') ? GPUAdapterInfo : null;
      info = InfoCtor && InfoCtor.prototype ? Object.create(InfoCtor.prototype) : {};
      var fields = [
        ['vendor', String(INFO.vendor || '')],
        ['architecture', String(INFO.architecture || '')],
        ['device', String(INFO.device || '')],
        ['description', String(INFO.description || '')]
      ];
      for (var i = 0; i < fields.length; i++) {
        try {
          Object.defineProperty(info, fields[i][0], {
            get: mkGetter(fields[i][0], (function (val) {
              return function () { return val; };
            })(fields[i][1])),
            enumerable: true, configurable: true
          });
        } catch (e) {}
      }

      var adapter;
      var AdapterCtor = (typeof GPUAdapter !== 'undefined') ? GPUAdapter : null;
      adapter = AdapterCtor && AdapterCtor.prototype ? Object.create(AdapterCtor.prototype) : {};
      try {
        Object.defineProperty(adapter, 'info', {
          get: mkGetter('info', function () { return info; }),
          enumerable: true, configurable: true
        });
        Object.defineProperty(adapter, 'features', {
          get: mkGetter('features', function () { return gpuFeatures(); }),
          enumerable: true, configurable: true
        });
        Object.defineProperty(adapter, 'limits', {
          get: mkGetter('limits', function () { return gpuLimits(); }),
          enumerable: true, configurable: true
        });
      } catch (e) {}

      // requestDevice：检测站会调它一次看会不会抛。给一个最小 device，
      // 但**不给** createShaderModule 之类的真能力 —— 那需要真 GPU。
      var reqDevice = mkMethod('requestDevice', 0, function () {
        return Promise.resolve({
          queue: { submit: mkMethod('submit', 0, function () {}) },
          destroy: mkMethod('destroy', 0, function () {}),
          lost: new Promise(function () {}),
          features: gpuFeatures(),
          limits: gpuLimits()
        });
      });
      defMethod(adapter, 'requestDevice', reqDevice);
      return adapter;
    }

    function makeGPU() {
      var gpu;
      var GPUCtor = (typeof GPU !== 'undefined') ? GPU : null;
      gpu = GPUCtor && GPUCtor.prototype ? Object.create(GPUCtor.prototype) : {};

      var ADAPTER = null;
      defMethod(gpu, 'requestAdapter', mkMethod('requestAdapter', 0, function () {
        // 原生语义：同一次会话里多次 requestAdapter 返回的 adapter 不保证 ===，
        // 但内容相同。这里每次给新的（更接近原生）。
        return Promise.resolve(makeAdapter());
      }));
      defMethod(gpu, 'getPreferredCanvasFormat', mkMethod('getPreferredCanvasFormat', 0, function () {
        // 用该内核在该 OS 下的真实取值（CFG.webGpuFormat，由 Go 侧给出）。
        // 硬编码 bgra8unorm 会与"同一后端的其它读数"矛盾。
        return CFG.webGpuFormat || 'bgra8unorm';
      }));
      // wgslLanguageFeatures：Chrome 150 是 Set（不是数组）。
      try {
        Object.defineProperty(gpu, 'wgslLanguageFeatures', {
          get: mkGetter('wgslLanguageFeatures', function () {
            var s;
            try { s = new Set(['readonly_and_readwrite_storage_textures']); } catch (e) { s = []; }
            return s;
          }),
          enumerable: true, configurable: true
        });
      } catch (e) {}
      return gpu;
    }

    // ---- 关键：内核里 navigator.gpu **存在**，只是 requestAdapter() 恒 null ----
    //
    // 实测（vendor fingerprint-chromium 150，headless，Linux 宿主，
    // --fingerprint-platform=windows）：
    //
    //   typeof navigator.gpu            === 'object'      ← 有！
    //   navigator.gpu.getPreferredCanvasFormat() === 'rgba8unorm'
    //   await navigator.gpu.requestAdapter()     === null ← 没有适配器
    //
    // 也就是说这不是"属性不存在"，而是"属性在、但后端没 GPU 设备"。
    // 旧写法（以及 FEATURES #5 的原始描述）假设的是 undefined —— 按那个假设
    // 写的实现要么不生效（有值就跳过），要么把整个 gpu 对象替换掉（连
    // getPreferredCanvasFormat 的 rgba8unorm 都换成假的 bgra8unorm，
    // 反而制造了新的不一致：真实 headless Windows 也报 rgba8unorm）。
    //
    // 正确修法是**只补 requestAdapter 的返回值**：
    //   - gpu 对象本身、其原型链、其它属性一律不动；
    //   - 包装 requestAdapter：先等原生结果，非 null 就用真的，
    //     null 才回退到我们造的 adapter（这样真 GPU 环境完全不受影响）；
    //   - getPreferredCanvasFormat 也**不换**：原生值就是这个内核的真实行为，
    //     改成 bgra8unorm 反而与"同一个后端"矛盾。
    var origGPU = null;
    try { origGPU = nav.gpu; } catch (e) { origGPU = null; }

    function installFallbackAdapter(gpuObj) {
      if (!gpuObj || typeof gpuObj.requestAdapter !== 'function') return;
      var origReq = gpuObj.requestAdapter;
      var patched = mkMethod('requestAdapter', 0, function () {
        var self = this;
        var args = arguments;
        var p;
        try {
          p = origReq.apply(self, args);
        } catch (e) {
          return Promise.resolve(makeAdapter());
        }
        if (!p || typeof p.then !== 'function') {
          return Promise.resolve(makeAdapter());
        }
        return p.then(function (real) {
          // 原生给了真 adapter → 用它（真 GPU 环境下我们不该介入）。
          return real || makeAdapter();
        }, function () {
          return makeAdapter();
        });
      });
      defMethod(gpuObj, 'requestAdapter', patched);
      // 原型上若也有（页面会走 GPU.prototype.requestAdapter.call(gpu)），一并包。
      try {
        if (typeof GPU !== 'undefined' && GPU.prototype &&
            typeof GPU.prototype.requestAdapter === 'function') {
          var origProtoReq = GPU.prototype.requestAdapter;
          defMethod(GPU.prototype, 'requestAdapter', mkMethod('requestAdapter', 0, function () {
            var p2;
            try {
              p2 = origProtoReq.apply(this, arguments);
            } catch (e) {
              return Promise.resolve(makeAdapter());
            }
            if (!p2 || typeof p2.then !== 'function') return Promise.resolve(makeAdapter());
            return p2.then(function (real) { return real || makeAdapter(); },
                           function () { return makeAdapter(); });
          }));
        }
      } catch (e) {}
    }

    if (origGPU && typeof origGPU.requestAdapter === 'function') {
      // 属性在（本例的真实情形）：只包 requestAdapter。
      installFallbackAdapter(origGPU);
      return;
    }

    // 属性真的不存在（理论上某些构建）：整体补一个，但
    // getPreferredCanvasFormat 用该 OS 的原生取值，不硬编码 bgra8unorm。
    var GPUOBJ = makeGPU();
    patchGetters(N, {
      gpu: function () { return GPUOBJ; }
    });
    try {
      var d = Object.getOwnPropertyDescriptor(nav, 'gpu');
      if (d && !d.get) {
        Object.defineProperty(nav, 'gpu', {
          get: mkGetter('gpu', function () { return GPUOBJ; }),
          enumerable: true, configurable: true
        });
      }
    } catch (e) {}
  }
