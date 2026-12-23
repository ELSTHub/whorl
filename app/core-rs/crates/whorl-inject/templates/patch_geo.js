
  // =========================================================
  // 9d) Permissions + Geolocation（FEATURES #29）
  // =========================================================
  function patchGeo() {
    if (!HAS_DOM) return;
    var STATE = CFG.geoState || 'prompt';

    // ---- 1) Permissions.query('geolocation') ----
    if (typeof Permissions !== 'undefined' && Permissions.prototype.query) {
      var origQuery = Permissions.prototype.query;
      defMethod(Permissions.prototype, 'query', mkMethod('query', 1, function (params) {
        var name = params && params.name;
        if (name === 'geolocation') {
          // 返回一个 PermissionStatus 形状的对象（state 是 getter、ondownchange 可挂）。
          var st;
          var StatusCtor = (typeof PermissionStatus !== 'undefined') ? PermissionStatus : null;
          st = StatusCtor && StatusCtor.prototype ? Object.create(StatusCtor.prototype) : {};
          try {
            Object.defineProperty(st, 'state', {
              get: mkGetter('state', function () { return STATE; }),
              enumerable: true, configurable: true
            });
            Object.defineProperty(st, 'name', {
              get: mkGetter('name', function () { return 'geolocation'; }),
              enumerable: true, configurable: true
            });
            Object.defineProperty(st, 'onchange', {
              value: null, writable: true, enumerable: true, configurable: true
            });
          } catch (e) {}
          return Promise.resolve(st);
        }
        // 其它权限原样转发（接收者校验靠原生自己抛）。
        return origQuery.apply(this, arguments);
      }));
    }

    if (STATE === 'prompt') {
      // ask：原生行为，一个字节都不改（见上方注释）。
      return;
    }

    var geo = G.navigator && G.navigator.geolocation;
    if (!geo) return;
    var GeoCtor = (typeof Geolocation !== 'undefined') ? Geolocation : null;
    var proto = (GeoCtor && GeoCtor.prototype) ? GeoCtor.prototype
              : (Object.getPrototypeOf(geo) || null);
    if (!proto) return;

    function nowMs() { return Date.now(); }

    function makePosition() {
      var lat = Number(CFG.geoLat) || 0;
      var lon = Number(CFG.geoLon) || 0;
      var pos;
      var PosCtor = (typeof GeolocationPosition !== 'undefined') ? GeolocationPosition : null;
      pos = PosCtor && PosCtor.prototype ? Object.create(PosCtor.prototype) : {};
      var coords;
      var CoordsCtor = (typeof GeolocationCoordinates !== 'undefined') ? GeolocationCoordinates : null;
      coords = CoordsCtor && CoordsCtor.prototype ? Object.create(CoordsCtor.prototype) : {};
      var cprops = [
        ['latitude', lat], ['longitude', lon],
        // 精度米：真实 GPS/WiFi 定位在城市级是 20-2000m。恒 0 或恒 1 都假。
        ['accuracy', 30],
        ['altitude', null], ['altitudeAccuracy', null], ['heading', null], ['speed', null]
      ];
      for (var i = 0; i < cprops.length; i++) {
        try {
          Object.defineProperty(coords, cprops[i][0], {
            get: mkGetter(cprops[i][0], (function (v) { return function () { return v; }; })(cprops[i][1])),
            enumerable: true, configurable: true
          });
        } catch (e) {}
      }
      try {
        Object.defineProperty(pos, 'coords', {
          get: mkGetter('coords', function () { return coords; }),
          enumerable: true, configurable: true
        });
        Object.defineProperty(pos, 'timestamp', {
          get: mkGetter('timestamp', function () { return nowMs(); }),
          enumerable: true, configurable: true
        });
      } catch (e) {}
      return pos;
    }

    function makeError() {
      // 真机的 GeolocationPositionError 是 DOMException 之外的独立类型，
      // code/message 都是只读 getter，PERMISSION_DENIED 常量挂在构造器上。
      var e;
      var ErrCtor = (typeof GeolocationPositionError !== 'undefined') ? GeolocationPositionError : null;
      e = ErrCtor && ErrCtor.prototype ? Object.create(ErrCtor.prototype) : {};
      var eprops = [['code', 1], ['message', 'User denied Geolocation'], ['PERMISSION_DENIED', 1]];
      for (var i = 0; i < eprops.length; i++) {
        try {
          Object.defineProperty(e, eprops[i][0], {
            get: mkGetter(eprops[i][0], (function (v) { return function () { return v; }; })(eprops[i][1])),
            enumerable: true, configurable: true
          });
        } catch (err) {}
      }
      return e;
    }

    var watching = {};

    function invoke(success, error, delayed, val, isErr) {
      // 真机的回调是**异步**的（至少一个任务之后）。同步回调是明显的破绽。
      setTimeout(function () {
        try {
          if (isErr) {
            if (typeof error === 'function') error(val);
          } else {
            if (typeof success === 'function') success(val);
          }
        } catch (e) {}
      }, delayed);
    }

    defMethod(proto, 'getCurrentPosition', mkMethod('getCurrentPosition', 1, function (success, error, options) {
      if (STATE === 'denied') {
        invoke(success, error, 0, makeError(), true);
        return undefined;
      }
      // granted：有坐标就给，没坐标（autoIpMatch 但代理没给经纬度）就报
      // POSITION_UNAVAILABLE(code 2) —— 比编一个 (0,0) 诚实。
      if (!CFG.geoValid) {
        var e2;
        var ErrCtor = (typeof GeolocationPositionError !== 'undefined') ? GeolocationPositionError : null;
        e2 = ErrCtor && ErrCtor.prototype ? Object.create(ErrCtor.prototype) : {};
        try {
          Object.defineProperty(e2, 'code', {
            get: mkGetter('code', function () { return 2; }), enumerable: true, configurable: true
          });
          Object.defineProperty(e2, 'message', {
            get: mkGetter('message', function () { return 'Position unavailable'; }),
            enumerable: true, configurable: true
          });
        } catch (err) {}
        invoke(success, error, 0, e2, true);
        return undefined;
      }
      invoke(success, error, 0, makePosition(), false);
      return undefined;
    }));

    defMethod(proto, 'watchPosition', mkMethod('watchPosition', 1, function (success, error, options) {
      var id = Math.floor(Math.random() * 2147483647) + 1;
      if (STATE === 'denied') {
        invoke(success, error, 0, makeError(), true);
        return id;
      }
      if (!CFG.geoValid) {
        var e3;
        var ErrCtor = (typeof GeolocationPositionError !== 'undefined') ? GeolocationPositionError : null;
        e3 = ErrCtor && ErrCtor.prototype ? Object.create(ErrCtor.prototype) : {};
        try {
          Object.defineProperty(e3, 'code', {
            get: mkGetter('code', function () { return 2; }), enumerable: true, configurable: true
          });
        } catch (err) {}
        invoke(success, error, 0, e3, true);
        return id;
      }
      // 真机 watch 每 ~1s 回调一次。这里只回一次首个位置，然后按 1s 间隔
      // 重复（坐标不变但 timestamp 每次不同 —— 静止设备的真实形状）。
      watching[id] = true;
      (function loop() {
        if (!watching[id]) return;
        invoke(success, error, 0, makePosition(), false);
        setTimeout(loop, 1000);
      })();
      return id;
    }));

    defMethod(proto, 'clearWatch', mkMethod('clearWatch', 1, function (id) {
      delete watching[id];
    }));
  }
