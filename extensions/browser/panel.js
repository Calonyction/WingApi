"use strict";
const input = document.querySelector("input");
const button = document.querySelector("button");
const statusLine = document.querySelector("output");
let active;
const sensitive = name => /authorization|cookie|token|secret|password|apikey|accesskey|signature|credential|session|privatekey|merchantkey|aeskey|signkey|encryptionkey|clientkey|passwd|^(key|auth|pwd|sig|sign|otp|pin|cvv|cvc|cardnumber)$/i.test(name.replace(/[-_ ]/g, ""));
const headers = part => (part.headers || []).filter(h => !sensitive(h.name) &&
  !/^(referer|location|proxy-.*)$/i.test(h.name) && h.value.length <= 2048).slice(0, 64);
function jsonText(text) {
  if (!text || text.length > 32768 || !/^\s*[[{]/.test(text)) return;
  try {
    // 保留原文里的大整数，包含凭据的字段在本机接收端入队前统一清洗。
    JSON.parse(text);
    return text;
  } catch { return; }
}
function stop(message) {
  chrome.devtools.network.onRequestFinished.removeListener(capture);
  active?.controller.abort();
  active = null;
  button.textContent = "开始";
  input.disabled = false;
  input.value = "";
  statusLine.textContent = message;
}
function capture(entry) {
  const run = active;
  const url = new URL(entry.request.url);
  if (!run || url.origin !== run.origin || url.username || url.password) return;
  if (run.pending >= 16) { run.dropped++; return; }
  for (const key of [...url.searchParams.keys()]) if (sensitive(key)) url.searchParams.delete(key);
  url.hash = "";
  run.pending++;
  const req = entry.request, res = entry.response;
  const send = async (content, encoding) => {
    if (active !== run) return;
    const post = req.postData;
    const row = { startedDateTime: entry.startedDateTime, time: entry.time,
      request: {method: req.method, url: url.href, headers: headers(req), bodySize: req.bodySize,
        postData: post && {mimeType: post.mimeType, text: jsonText(post.text)}},
      response: {status: res.status, headers: headers(res),
        content: {size: res.content.size, mimeType: res.content.mimeType,
          text: !encoding ? jsonText(content) : undefined}}
    };
    try {
      const result = await fetch(run.endpoint, {method: "POST", credentials: "omit", redirect: "error",
        headers: {"Content-Type": "application/json"}, body: JSON.stringify(row), signal: run.controller.signal});
      if (active !== run) return;
      if (result.ok) run.count++; else if ([400,413].includes(result.status)) run.dropped++; else throw Error();
      statusLine.textContent = run.origin + " · 已记录 " + run.count + " · 跳过 " + run.dropped;
    } catch {
      if (active === run) stop("连接已断开，请检查 WingApi 配对地址");
    } finally { run.pending--; }
  };
  if (res.content.size > 0 && res.content.size <= 32768 && /json/i.test(res.content.mimeType)) entry.getContent(send);
  else send();
}
document.querySelector("form").onsubmit = event => {
  event.preventDefault();
  if (active) return stop("已停止");
  try {
    const target = new URL(input.value.trim());
    const origin = new URL(target.hash.slice(1)).origin;
    if (target.protocol !== "http:" || target.hostname !== "127.0.0.1" || !target.port ||
        target.username || target.password || target.search || !/^\/pair_[0-9a-f]{32}$/.test(target.pathname) ||
        !/^https?:\/\//.test(origin) || origin === target.origin) throw Error();
    target.hash = "";
    active = {origin, endpoint: target.href, controller: new AbortController(), count: 0, pending: 0, dropped: 0};
    input.disabled = true;
    button.textContent = "停止";
    statusLine.textContent = "正在记录 " + origin;
    chrome.devtools.network.onRequestFinished.addListener(capture);
  } catch { statusLine.textContent = "请粘贴 WingApi 生成的完整配对地址"; }
};
