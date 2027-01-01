// 仅桌面发送在独立的请求运行时中安装。各步骤共享预算，日志随步骤结果批量返回。
(() => {
  const {getOwnPropertyDescriptor: descriptor} = Object;
  const {stringify} = JSON;
  const isArray = Array.isArray;
  const slice = Function.prototype.call.bind(String.prototype.slice);
  let lines, count = 0, remaining = 65536, omitted = false;
  return (level, args) => {
    if (!level) {
      if (!lines && !omitted) return;
      const batch = stringify([lines ?? [], omitted]);
      lines = undefined;
      omitted = false;
      return batch;
    }
    if (count >= 200 || remaining < 32) { omitted = true; return false; }
    let text = level + "  ", fields = 32;
    const limit = Math.min(4096, remaining);
    function append(v, depth) {
      if (text.length >= limit) return;
      if (typeof v === "string") {
        const s = slice(v, 0, limit - text.length);
        text += depth ? stringify(s) : s;
        if (s.length < v.length) text += "…";
      } else if (v === null || typeof v !== "object") {
        text += typeof v === "function" ? "[Function]" :
                typeof v === "bigint" ? "[BigInt]" : String(v);
      } else {
        if (ArrayBuffer.isView(v)) { text += "[TypedArray]"; return; }
        if (depth >= 3 || !fields) { text += "…"; return; }
        const array = isArray(v);
        text += array ? "[" : "{";
        let n = 0;
        // 不访问 getter，不执行对象的 toJSON 或 toString。数组只读取前几个下标。
        const field = key => {
          if (n++) text += ", ";
          if (!fields || text.length >= limit) { text += "…"; return false; }
          fields--;
          if (!array) text += slice(key, 0, 128) + ": ";
          const d = descriptor(v,key);
          if (d && "value" in d) append(d.value, depth+1);
          else text += d ? "[Getter]" : "…";
          return true;
        };
        if (array) {
          const length = descriptor(v, "length").value;
          for (let i=0; i<length && field(i); i++) {}
        } else {
          for (const k in v) if (Object.hasOwn(v,k) && !field(k)) break;
        }
        text += array ? "]" : "}";
      }
    }
    try {
      for (let i=0; i<args.length; i++) {
        if (i >= 32 || text.length >= limit) { text += "…"; break; }
        if (i) text += " ";
        append(args[i], 0);
      }
    } catch { text += "[…]"; }
    if (text.length > limit) text = slice(text, 0, limit-1) + "…";
    // ASCII 短行无需逐字计数，长行按 UTF-8 字节截断，保留完整代理对。
    if (!text.isWellFormed()) text = text.toWellFormed();
    let size = text.length;
    if (/[^\x00-\x7f]/.test(text)) {
      size = 0;
      for (let i=0; i<text.length; i++) {
        const c = text.codePointAt(i);
        size += c < 128 ? 1 : c < 2048 ? 2 : c < 65536 ? 3 : 4;
        if (size > limit-3) { text = slice(text,0,i) + "…"; size = limit; break; }
        if (c >= 65536) i++;
      }
    }
    remaining -= size;
    count++;
    (lines ??= []).push(text);
    return true;
  };
})()
