(() => {
  "use strict";
  // 只在当前请求中缓存。每个步骤独立函数作用域，共享显式导出的全局方法。
  const modules = new Map();
  const AsyncFunction = Object.getPrototypeOf(async function(){}).constructor;
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  function btoa(text) {
    text=String(text);
    let bits=0, value=0, out="";
    for(let i=0;i<text.length;i++){
      const byte=text.charCodeAt(i);
      if(byte>255) throw Error();
      value=(value<<8)|byte; bits+=8;
      while(bits>=6){bits-=6;out+=alphabet[(value>>>bits)&63]}
    }
    if(bits)out+=alphabet[(value<<(6-bits))&63];
    return out.padEnd(Math.ceil(out.length/4)*4,"=");
  }
  function atob(text) {
    text=String(text).replace(/\s/g,"").replace(/=+$/,"");
    if(text.length%4===1)throw Error();
    let bits=0,value=0,out="";
    for(const ch of text){
      const v=alphabet.indexOf(ch);
      if(v<0)throw Error();
      value=(value<<6)|v;bits+=6;
      if(bits>=8){bits-=8;out+=String.fromCharCode((value>>>bits)&255)}
    }
    return out;
  }
  class Buffer extends Uint8Array {
    static from(input,enc="utf8") {
      if(typeof input!=="string")return new Buffer(input);
      let s;
      switch(String(enc).toLowerCase()){
        case "base64":s=atob(input);break;
        case "base64url":s=atob(input.replace(/-/g,"+").replace(/_/g,"/"));break;
        case "hex":return new Buffer((input.match(/[0-9a-f]{2}/ig)||[]).map(v=>parseInt(v,16)));
        case "binary":case "latin1":s=input;break;
        default:s=unescape(encodeURIComponent(input));
      }
      return new Buffer(Uint8Array.from(s,c=>c.charCodeAt(0)));
    }
    toString(enc="utf8"){
      let s="";
      for(const b of this)s+=String.fromCharCode(b);
      switch(String(enc).toLowerCase()){
        case "base64":return btoa(s);
        case "base64url":return btoa(s).replace(/\+/g,"-").replace(/\//g,"_").replace(/=+$/,"");
        case "hex":return Array.from(this,b=>b.toString(16).padStart(2,"0")).join("");
        case "latin1":case "binary":return s;
        default:return decodeURIComponent(escape(s));
      }
    }
  }
  Object.assign(globalThis,{Buffer,atob,btoa,console:{log(){},error(){},warn(){},info(){},debug(){}},
    crypto:{getRandomValues(bytes){
      const raw=_random(bytes.byteLength);
      if(!raw)throw Error();
      new Uint8Array(bytes.buffer,bytes.byteOffset,bytes.byteLength).set(Buffer.from(raw,"base64"));
      return bytes;
    }}
  });
  // Web Crypto 仅适配参数与返回类型。密钥材料放在当前请求的私有映射中。
  const webKeys=new WeakMap();
  const algorithm=a=>String(a?.name??a).toUpperCase();
  function binary(value){
    if(value instanceof ArrayBuffer)return new Uint8Array(value);
    if(ArrayBuffer.isView(value))return new Uint8Array(value.buffer,value.byteOffset,value.byteLength);
    throw TypeError("BufferSource");
  }
  const encoded=value=>Buffer.from(binary(value)).toString("base64");
  const decoded=value=>Buffer.from(value,"base64").buffer;
  class TextEncoder {
    get encoding(){return "utf-8"}
    encode(value=""){return new Uint8Array(Buffer.from(String(value)))}
  }
  class TextDecoder {
    constructor(label="utf-8",options={}){
      if(!/^utf-?8$/i.test(label))throw RangeError();
      this.fatal=!!options.fatal;
      this.ignoreBOM=!!options.ignoreBOM;
    }
    get encoding(){return "utf-8"}
    decode(value=new ArrayBuffer(0),options={}){
      if(options.stream)throw Error("WINGAPI_WEB");
      const text=checked(_utf8(encoded(value),this.fatal),"WINGAPI_UTF8");
      return this.ignoreBOM?text:text.replace(/^\uFEFF/,"");
    }
  }
  function hashName(a){
    const hash=algorithm(a);
    if(!["SHA-1","SHA-256","SHA-384","SHA-512"].includes(hash))throw Error("WINGAPI_WEB");
    return hash.replace("-","");
  }
  function getKey(a,key,use){
    const entry=webKeys.get(key);
    if(!entry||entry.name!==algorithm(a)||!entry.uses.includes(use))throw Error("WINGAPI_WEB");
    return entry;
  }
  function webAes(a,key,data,decrypt){
    const entry=getKey(a,key,decrypt?"decrypt":"encrypt");
    return decoded(checked(_aes(encoded(data),entry.raw,encoded(a.iv),"CBC",true,decrypt),"WINGAPI_AES"));
  }
  function webSignature(a,key,data,signature,verify){
    const entry=getKey(a,key,verify?"verify":"sign"), input=encoded(data);
    if(entry.name==="HMAC"){
      if(verify)return _verifyHmac(entry.hash,entry.raw,input,encoded(signature));
      const mac=checked(_digest("hmac"+entry.hash.toLowerCase(),input,entry.raw),"WINGAPI_DIGEST");
      return decoded(mac);
    }
    const alg=entry.hash+"withRSA";
    return verify?checked(_verify(alg,entry.raw,input,encoded(signature)),"WINGAPI_RSA")
      :decoded(checked(_rsa(alg,entry.raw,input),"WINGAPI_RSA"));
  }
  globalThis.crypto.subtle={
    async importKey(format,data,a,extractable,usages){
      const name=algorithm(a), bytes=binary(data), raw=encoded(bytes);
      let type="secret",allowed,hash;
      if(name==="AES-CBC"&&format==="raw"&&[16,24,32].includes(bytes.length)){
        allowed=["encrypt","decrypt"];
      }else if(name==="HMAC"&&format==="raw"&&bytes.length&&(a.length==null||a.length===bytes.length*8)){
        hash=hashName(a.hash);allowed=["sign","verify"];
      }else if(name==="RSASSA-PKCS1-V1_5"&&["pkcs8","spki"].includes(format)){
        hash=hashName(a.hash);
        type=format==="pkcs8"?"private":"public";
        if(!_validRsa(raw,type==="private"))throw Error("WINGAPI_RSA");
        allowed=type==="private"?["sign"]:["verify"];
      }else throw Error("WINGAPI_WEB");
      const uses=Array.from(usages);
      if((!uses.length&&type!=="public")||uses.some(u=>!allowed.includes(u)))throw Error("WINGAPI_WEB");
      const key=Object.freeze({type,extractable:!!extractable,usages:Object.freeze(uses),
        algorithm:Object.freeze({name:name==="RSASSA-PKCS1-V1_5"?"RSASSA-PKCS1-v1_5":name,
          ...(hash?{hash:{name:algorithm(a.hash)}}:{}),...(type==="secret"?{length:bytes.length*8}:{})})});
      webKeys.set(key,{name,hash,raw,uses});
      return key;
    },
    async digest(a,data){return decoded(checked(_digest(hashName(a).toLowerCase(),encoded(data),""),"WINGAPI_DIGEST"))},
    async encrypt(a,key,data){return webAes(a,key,data,false)},
    async decrypt(a,key,data){return webAes(a,key,data,true)},
    async sign(a,key,data){return webSignature(a,key,data,null,false)},
    async verify(a,key,signature,data){return webSignature(a,key,data,signature,true)}
  };
  Object.assign(globalThis,{TextEncoder,TextDecoder});
  function call(message){
    const reply=_host(JSON.stringify(message));
    if(!reply)throw Error("WINGAPI_ASYNC");
    const value=JSON.parse(reply);
    if(value.error)throw Error(value.error);
    return value.result;
  }
  function library(name){
    if(!modules.has(name)){
      const src=_module(name)??call({kind:"module",name});
      if(!src)throw Error("WINGAPI_MODULE");
      const m={exports:{}};
      modules.set(name,m.exports);
      try{new Function("module","exports","require",src).call(m.exports,m,m.exports,load);}
      catch(e){modules.delete(name);throw e}
      modules.set(name,m.exports);
    }
    return modules.get(name);
  }
  // 脚本沿用原有 API。此处只转换参数及编码，密码运算均交给 Rust。
  function checked(value,error){
    if(value==null)throw Error(error);
    return value;
  }
  class WordArray {
    constructor(base64){this.base64=base64}
    get sigBytes(){return Math.floor(this.base64.replace(/=+$/,"").length*3/4)}
    get words(){
      const bytes=Buffer.from(this.base64,"base64"),words=[];
      for(let i=0;i<bytes.length;i++)words[i>>>2]|=bytes[i]<<(24-(i%4)*8);
      return words;
    }
    toString(format=enc.Hex){return format.stringify(this)}
    clone(){return new WordArray(this.base64)}
    concat(other){
      this.base64=btoa(atob(this.base64)+atob(other.base64));
      return this;
    }
    static create(words=[],size){
      if(words instanceof Uint8Array)return new WordArray(Buffer.from(words).toString("base64"));
      const bytes=new Buffer(size??words.length*4);
      for(let i=0;i<bytes.length;i++)bytes[i]=(words[i>>>2]>>>(24-(i%4)*8))&255;
      return new WordArray(bytes.toString("base64"));
    }
    static random(n){return new WordArray(checked(_random(n),"WINGAPI_DIGEST"))}
  }
  const enc={};
  for(const [name,format] of Object.entries({Hex:"hex",Base64:"base64",Base64url:"base64url",Utf8:"utf8",Latin1:"latin1"})){
    enc[name]={
      parse:text=>new WordArray(Buffer.from(text,format).toString("base64")),
      stringify:w=>format==="base64"?w.base64:Buffer.from(w.base64,"base64").toString(format)
    };
  }
  function inputOf(v){
    if(v instanceof WordArray)return v.base64;
    if(v instanceof Uint8Array)return Buffer.from(v).toString("base64");
    if(typeof v==="string")return ":"+v;
    throw Error("WINGAPI_DIGEST");
  }
  const cryptoJS={enc,lib:{WordArray},mode:{CBC:"CBC",ECB:"ECB"},pad:{Pkcs7:"Pkcs7",NoPadding:"NoPadding"}};
  for(const algorithm of ["MD5","SHA1","SHA224","SHA256","SHA384","SHA512"]){
    const digest=(name,text,key)=>new WordArray(checked(_digest(name.toLowerCase(),inputOf(text),inputOf(key)),"WINGAPI_DIGEST"));
    cryptoJS[algorithm]=text=>digest(algorithm,text,"");
    cryptoJS["Hmac"+algorithm]=(text,key)=>digest("Hmac"+algorithm,text,key);
  }
  function aes(data,key,cfg,decrypt){
    const mode=cfg.mode??"CBC",padding=cfg.padding??"Pkcs7";
    if(!["CBC","ECB"].includes(mode)||!["Pkcs7","NoPadding"].includes(padding))throw Error("WINGAPI_AES");
    const result=_aes(data,inputOf(key),inputOf(cfg.iv??""),mode,padding==="Pkcs7",decrypt);
    return new WordArray(checked(result,"WINGAPI_AES"));
  }
  cryptoJS.AES={
    encrypt(text,key,cfg={}){
      const encoded=aes(inputOf(text),key,cfg,false);
      const ciphertext=typeof key==="string"?new WordArray(btoa(atob(encoded.base64).slice(16))):encoded;
      return {ciphertext,key,iv:cfg.iv,toString:()=>encoded.base64};
    },
    decrypt(value,key,cfg={}){
      const data=typeof value==="string"?value:typeof key==="string"?value.toString():value.ciphertext.base64;
      return aes(data,key,cfg,true);
    }
  };
  const hex2b64=s=>enc.Hex.parse(s).base64;
  const b64tohex=s=>new WordArray(s).toString();
  function Signature(options){
    let key, message=":";
    const alg=String(options.alg).replace(/-/g,"").replace(/^sha/i,"SHA").replace(/withrsa$/i,"withRSA");
    const init=k=>{key=k;message=":"};
    function updateString(s){
      message=message.startsWith(":")?message+String(s):btoa(atob(message)+unescape(encodeURIComponent(String(s))));
    }
    function updateHex(s){
      const raw=message.startsWith(":")?unescape(encodeURIComponent(message.slice(1))):atob(message);
      message=btoa(raw+atob(hex2b64(s)));
    }
    const sign=()=>b64tohex(checked(_rsa(alg,key,message),"WINGAPI_RSA"));
    const verify=s=>checked(_verify(alg,key,message,hex2b64(s)),"WINGAPI_RSA");
    return {init,initSign:init,initVerifyByPublicKey:init,updateString,updateHex,sign,verify,
      signString(s){updateString(s);return sign()},signHex(s){updateHex(s);return sign()}};
  }
  const Cipher={
    encrypt(text,key,mode="RSA"){
      if(mode!=="RSA")throw Error("WINGAPI_RSA");
      return b64tohex(checked(_rsa("encrypt",key,inputOf(text)),"WINGAPI_RSA"));
    },
    decrypt(hex,key,mode="RSA"){
      if(mode!=="RSA")throw Error("WINGAPI_RSA");
      return new WordArray(checked(_rsa("decrypt",key,hex2b64(hex)),"WINGAPI_RSA")).toString(enc.Utf8);
    }
  };
  const crypto={Signature,Cipher,Util:{
    hashString:(s,alg)=>new WordArray(checked(_digest(alg.toLowerCase(),inputOf(s),""),"WINGAPI_DIGEST")).toString(),
    hashHex:(s,alg)=>new WordArray(checked(_digest(alg.toLowerCase(),hex2b64(s),""),"WINGAPI_DIGEST")).toString()
  }};
  const rs={crypto,KJUR:{crypto},KEYUTIL:{getKey:key=>key},hex2b64,b64tohex};
  // 旧文件名仅为协议标识，绝不解析路径、加载文件或调用外部程序。
  async function executeAsync(file,params,options={}){
    const {className,method,paramTypes}=options;
    if(file!=="AesAndSign.jar" || !Array.isArray(params) || params.some(p=>typeof p!=="string") ||
       Object.keys(options).some(k=>!["className","method","paramTypes"].includes(k)) ||
       (paramTypes!==undefined && (!Array.isArray(paramTypes) || paramTypes.length!==params.length ||
           paramTypes.some(t=>t!=="String"&&t!=="java.lang.String")))) throw Error("WINGAPI_EXTERNAL");
    if(className==="utils.AesUtils" && method==="encrypt" && params.length===3)
      return checked(_aesUrl(...params),"WINGAPI_AES");
    if(className==="utils.SignUtils" && params.length===2 && ["generateSign","encryptWithPrivateKey"].includes(method))
      return checked(_rsa(method==="generateSign"?"SHA256withRSA":method,params[1],":"+params[0]),"WINGAPI_RSA");
    throw Error("WINGAPI_EXTERNAL");
  }
  function load(name){
    switch(name){
      case "crypto-js":return cryptoJS;
      case "jsrsasign":return rs;
      case "moment":return library(name);
      case "buffer":return {Buffer};
      default:return library(String(name));
    }
  }
  Object.assign(globalThis,{require:load,CryptoJS:cryptoJS,pmlib:{rs}});
  return async input=>{
  const data=JSON.parse(input),req=data.request,res=data.response;
  const pending=[];
  const out={writes:[],tests:[]};
  const str=v=>typeof v==="object" && v!==null?JSON.stringify(v):String(v);
  const values=Object.assign(Object.create(null),data.vars);
  const replaceIn = s => {
    let value = String(s);
    for (let n = 0; n < 16 && value.includes("{{"); n++) {
      const last = value;
      value = value.replace(/\{\{([^{}]+)\}\}/g, (tag, k) => values[k.trim()] ?? _dynamic(k.trim()) ?? tag);
      if (value === last) break;
    }
    return value;
  };
  function scope(type, entries) {
    const map = type === "temp" ? values : Object.assign(Object.create(null),entries);
    return {
      get: key => map[key],
      has: key => Object.hasOwn(map,key),
      toObject: () => ({...map}),
      replaceIn,
      set(key, value) {
        if (value === undefined) throw Error();
        value = str(value);
        map[key] = values[key] = value;
        out.writes.push({scope:type, key:String(key), value});
      },
      clear(){for(const key of Object.keys(map))if(!key.startsWith("$"))this.unset(key)},
      unset(key) {
        delete map[key]; delete values[key];
        out.writes.push({scope:type, key:String(key), value:null});
      }
    };
  }
function fields(rows,name,header=false){
    const same=(a,b)=>header?a.toLowerCase()===String(b).toLowerCase():a===b;
    const dirty=()=>{out[name]=rows};
    const entry=f=>({
      get key(){return f.name}, set key(v){f.name=String(v);dirty()},
      get value(){return f.value}, set value(v){
        if(f.type==="file")throw Error("WINGAPI_FILE");
        f.value=str(v);dirty();
      },
      get type(){return f.type||"text"},
      get disabled(){return !f.enabled},set disabled(v){f.enabled=!v;dirty()}
    });
    const list=()=>rows.filter(f=>f.enabled).map(entry);
    const api={
      all:list,toJSON:()=>list().map(f=>({key:f.key,value:f.value})),
      toObject:()=>Object.fromEntries(list().map(f=>[f.key,f.value])),
      each:fn=>list().forEach(fn),find:fn=>list().find(fn),map:fn=>list().map(fn),
      filter:fn=>list().filter(fn),count:()=>list().length,idx:i=>list()[i],
      [Symbol.iterator]:()=>list()[Symbol.iterator](),
      get:key=>rows.find(f=>f.enabled&&same(f.name,key))?.value,
      has:key=>api.get(key)!==undefined,
      remove(key){rows=rows.filter(f=>!same(f.name,key.key??key));dirty()},
      clear(){rows=[];dirty()},
      append(key,value){api.add(typeof key==="object"?key:{key,value})},
      add(pair){
        if(!pair?.key || pair.type==="file")throw Error("WINGAPI_FILE");
        rows.push({name:String(pair.key),value:str(pair.value??""),enabled:!pair.disabled});dirty();
      },
      upsert(pair){api.remove(pair.key);api.add(pair)}
    };
    return api;
  }
  const query=fields(req.query,"query");
  const url={
    query,toString:()=>req.url,
    getPath:()=>replaceIn(req.url).replace(/^https?:\/\/[^/]+/,"").split("?")[0],
    getQueryString:()=>query.all().map(p=>encodeURIComponent(p.key)+"="+encodeURIComponent(replaceIn(p.value))).join("&"),
    update(v){out.url=req.url=String(v)}
  };
  const parts=fields(req.parts||[],"parts");
  const body={
    mode:req.mode==="multipart"?"formdata":req.mode==="form"?"urlencoded":req.mode==="file"?"file":"raw",
    get raw(){return req.body},set raw(v){out.body=req.body=str(v)},
    update(v){this.raw=v?.raw??v},
    formdata:parts,urlencoded:parts
  };
  const request={
    get url(){return url},set url(v){url.update(v)},
    get method(){return req.method},set method(v){out.method=req.method=String(v)},
    headers:fields(req.headers,"headers",true),body,
    addQueryParams(v){for(const p of Array.isArray(v)?v:[v])query.add(p)},
    removeQueryParams(key){query.remove(key)}
  };
  function expect(value, negate=false) {
    const test = ok => { if (!!ok === negate) throw Error("WINGAPI_TEST"); return api; };
    const api = {
      get not(){return expect(value,!negate)},
      get eqls(){return api.eql},
      eql: v => test(JSON.stringify(v) === JSON.stringify(value)),
      equal: v => test(value === v), equals: v => test(value === v),
      include: v => test(value.includes(v)), contain: v => test(value.includes(v)),
      lengthOf:v=>test(value.length===v), greaterThan:v=>test(value>v), lessThan:v=>test(value<v),
      above: v => test(value > v), below: v => test(value < v),
      within: (min,max) => test(value >= min && value <= max),
      least: v => test(value >= v), most: v => test(value <= v),
      oneOf: arr => test(arr.includes(value)), match: re => test(re.test(value)),
      property(key,v) {test(value!=null && Object.hasOwn(value,key)); if(arguments.length>1)test(value[key]===v);return expect(value[key]);},
      a: k => test((Array.isArray(value)?"array":typeof value) === k),
      get ok(){return test(value)}, get true(){return test(value === true)}, get false(){return test(value === false)},
      get empty(){return test(value.length===0)},get null(){return test(value===null)},
      get undefined(){return test(value===undefined)},get exist(){return test(value!=null)}
    };
    for (const key of ["to","be","is","have","and","that","which","with","at","of"]) api[key]=api;
    api.an=api.a;
    api.deep={equal:api.eql, eql:api.eql};
    return api;
  }
  const asResponse = (res, current=false) => res && ({
    code:res.code, responseTime:res.responseTime,responseSize:res.size??Buffer.from(res.body).length,
    status:res.status??({200:"OK",201:"Created",204:"No Content",400:"Bad Request",401:"Unauthorized",403:"Forbidden",404:"Not Found",500:"Internal Server Error"})[res.code]??"",
    get stream(){return Buffer.from(this.text())},
    headers:fields(res.headers.map(([name,value])=>({name,value,enabled:true})),"responseHeaders",true),
    text(){if(res.binary)return "";if(res.incomplete) throw Error(); return res.body},
    json(){return JSON.parse(this.text())},
    to:{have:{status:code=>{
      const result=expect(res.code).equal(code);
      if(current)out.expected_status=true;
      return result;
    },header:key=>expect(res.headers.some(([k])=>k.toLowerCase()===key.toLowerCase())).true},
        be:{get ok(){return expect(res.code).equal(200)},get clientError(){return expect(res.code).within(400,499)},get serverError(){return expect(res.code).within(500,599)},get json(){JSON.parse(res.body);return true},get success(){return expect(res.code>=200 && res.code<300).true}}}
  });
  function headerList(h){
    if(!h)return [];
    if(typeof h==="string")return h.split(/\r?\n/).filter(Boolean).map(line=>{
      const i=line.indexOf(":");if(i<1)throw Error();
      return {name:line.slice(0,i).trim(),value:line.slice(i+1).trim()};
    });
    const pairs=Array.isArray(h)?h:Object.entries(h).map(([key,value])=>({key,value}));
    return pairs.filter(p=>!p.disabled).map(p=>({name:String(p.key??p.name),value:replaceIn(p.value)}));
  }
  function sendRequest(arg,cb){
    const options=typeof arg==="string"?{url:arg}:arg;
    const method=options.method||"GET", body=options.body;
    const raw=typeof body==="string"?body:body?.raw??"";
    const mode=body?.mode||"raw";
    const input={kind:"http",url:replaceIn(options.url),method,
      headers:headerList(options.header??options.headers),body:replaceIn(raw),mode,
      parts:mode==="raw"?[]:headerList(body[mode]||[])};
    // 旧脚本用回调加载 pmlib 签名模块。仅解析这个确定的依赖，普通 HTTP 请求仍需宿主授权。
    const localModule=arg==="https://joolfe.github.io/postman-util-lib/dist/bundle.js" &&
      typeof cb==="function" && data.source.includes("pmlib.rs.");
    let task=Promise.resolve().then(()=>localModule
      ? {text:()=>'globalThis.pmlib={rs:require("jsrsasign")};'}
      : asResponse(call(input)));
    if(typeof cb==="function"){
      task=task.then(res=>cb(null,res),err=>cb(err,null));
      pending.push(task);
    }
    return task;
  }
  // 模板只输出纯文本，表格按行和列排版，不执行 HTML 或脚本。
  function render(template,model){
    const text=String(template).slice(0,65536).replace(/<(script|style)\b[^>]*>[\s\S]*?<\/\1>/gi,"")
      .replace(/<\/(td|th)>/gi,"\t").replace(/<\/(tr|p|div|li)>|<br\s*\/?>/gi,"\n").replace(/<[^>]+>/g,"");
    const lookup=(row,key)=>key.split(".").reduce((v,k)=>k==="this"?v:v!=null&&Object.hasOwn(v,k)?v[k]:undefined,row);
    const one=(part,row,i)=>part.replace(/\{\{\s*([@.\w-]+)\s*\}\}/g,(_,k)=>k==="@index"?String(i):str(lookup(row,k)??"").slice(0,4096));
    if(!text.trim()&&model!=null)return (typeof model==="object"?Object.entries(model).map(([k,v])=>k+"  "+str(v)).join("\n\n"):String(model)).slice(0,65536);
    let result="",pos=0;
    for(const m of text.matchAll(/\{\{#each\s+([\w.]+)\s*\}\}([\s\S]*?)\{\{\/each\}\}/g)){
      result+=one(text.slice(pos,m.index),model,0);pos=m.index+m[0].length;
      const rows=lookup(model,m[1]);
      if(Array.isArray(rows))for(let i=0;i<rows.length&&i<500&&result.length<65536;i++)result+=one(m[2],rows[i],i);
      if(result.length>=65536)break;
    }
    return (result+one(text.slice(pos),model,0)).slice(0,65536).trim();
  }
  const stop={};
  const execution={
    setNextRequest(id){out.next=id==null?"":String(id)},
    skipRequest(){if(res)throw Error();out.skip=true;throw stop},
    async runRequest(id,options={}){
      const variables=Object.fromEntries(Object.entries(options.variables??{}).map(([k,v])=>[k,str(v)]));
      return asResponse(call({kind:"run",id:String(id),variables}));
    }
  };
  const cookieMap=Object.create(null);
  for(const v of [...req.headers.filter(f=>f.enabled&&f.name.toLowerCase()==="cookie").map(f=>f.value),
    ...(res?.headers||[]).filter(([k])=>k.toLowerCase()==="set-cookie").map(([,v])=>v.split(";")[0])]){
    for(const entry of v.split(";")){const i=entry.indexOf("=");if(i>0)cookieMap[entry.slice(0,i).trim()]=entry.slice(i+1).trim()}
  }
  const pm={
    execution,
    cookies:{get:k=>cookieMap[k],has:k=>Object.hasOwn(cookieMap,k),toObject:()=>({...cookieMap})},
    vault:{
      async get(name){return call({kind:"vault",op:"get",name})??undefined},
      async set(name,value){call({kind:"vault",op:"set",name,value:str(value)});values["vault:"+name]=str(value)},
      async unset(name){call({kind:"vault",op:"unset",name});delete values["vault:"+name]}
    },
    request,response:asResponse(res,true),expect,sendRequest,info:{requestName:data.name,requestId:data.id,eventName:res?"test":"prerequest",iteration:data.index??0,iterationCount:data.count??1},
    executeAsync,
    iterationData:Object.freeze({get:k=>data.iteration?.[k],has:k=>Object.hasOwn(data.iteration??{},k),toObject:()=>({...data.iteration})}),
    visualizer:{
      set(template,model){
        out.visual=render(template,model);
      },
      clear(){out.visual=""}
    },
    collectionVariables:scope("collection",data.collection),
    variables:scope("temp"),environment:scope("env",data.env),globals:scope("global",data.globals),
    test(name,fn){
      const result=fn();
      if(result?.then)pending.push(result.then(()=>out.tests.push(String(name).slice(0,100))));
      else out.tests.push(String(name).slice(0,100));
    },
    require:load
  };
  pm.test.skip=()=>{};
  const legacy={get data(){return body.raw},get url(){return req.url},get method(){return req.method},headers:request.headers.toObject()};
  const script=new AsyncFunction("pm","request","postman",'"use strict";\n'+data.source);
  try{
    await script(pm,legacy,{setNextRequest:execution.setNextRequest});
    for(let i=0;i<pending.length;i++)await pending[i];
  }catch(e){if(e!==stop)throw e}
  return JSON.stringify(out);
  };
})()
