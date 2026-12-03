// Import only a pinned official revision; no build-time or runtime network dependency.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import {execFileSync} from 'node:child_process';
const root=path.resolve(import.meta.dirname,'..');
const at=process.argv.indexOf('--revision');
const revision=at>=0?process.argv[at+1]:JSON.parse(fs.readFileSync(path.join(root,'assets/material-symbols/provenance.json'),'utf8')).revision;
if(!/^[0-9a-f]{40}$/.test(revision??''))throw Error('Pass a full 40-character --revision SHA.');
const dir=path.join(root,'assets/material-symbols');
const fetched=[];
for(const style of ['Outlined','Rounded','Sharp'])for(const ext of ['ttf','codepoints']){
 const upstream=encodeURI('variablefont/MaterialSymbols'+style+'[FILL,GRAD,opsz,wght].'+ext).replaceAll('[','%5B').replaceAll(']','%5D');
 const url='https://raw.githubusercontent.com/google/material-design-icons/'+revision+'/'+upstream;
 const r=await fetch(url);if(!r.ok)throw Error(url+' '+r.status);
 const bytes=Buffer.from(await r.arrayBuffer());fetched.push({file:style+'.'+ext,url,bytes});
}
const maps=['Outlined','Rounded','Sharp'].map(style=>fetched.find(a=>a.file===style+'.codepoints').bytes.toString('utf8').trim().split(/\r?\n/).map(line=>line.trim().split(/\s+/)));
if(maps.some(map=>JSON.stringify(map)!==JSON.stringify(maps[0])))throw Error('Family maps differ; update the typed mapping before importing.');
const entries=maps[0].sort((a,b)=>a[0]<b[0]?-1:a[0]>b[0]?1:0);
if(new Set(entries.map(e=>e[0])).size!==entries.length||entries.some(([n,cp])=>!/^\w+$/.test(n)||!Number.isInteger(parseInt(cp,16))))throw Error('Invalid metadata');
const licenseUrl='https://raw.githubusercontent.com/google/material-design-icons/'+revision+'/LICENSE';
const license=await fetch(licenseUrl);if(!license.ok)throw Error('License unavailable');const licenseText=await license.text();
const quote=String.fromCharCode(39),slash=String.fromCharCode(92);
const entriesRust=entries.map(([name,cp])=>'MaterialSymbol {name:'+JSON.stringify(name)+',codepoint:'+quote+slash+'u{'+cp+'}'+quote+'},').join('\n');
const source=fs.readFileSync(path.join(root,'tools/symbols.template.rs'),'utf8').replace('/*ENTRIES*/',entriesRust);
// The full fonts go to the style's own package (md3-icons-<style>/assets), with the license beside them.
const fontDir=file=>path.join(root,'..','md3-icons-'+file.replace('.ttf','').toLowerCase());
fs.mkdirSync(dir,{recursive:true});for(const a of fetched){if(a.file.endsWith('.ttf')){const d=fontDir(a.file);fs.mkdirSync(path.join(d,'assets'),{recursive:true});fs.writeFileSync(path.join(d,'assets',a.file),a.bytes);fs.writeFileSync(path.join(d,'LICENSE'),licenseText);}else fs.writeFileSync(path.join(dir,a.file),a.bytes);}
fs.writeFileSync(path.join(dir,'LICENSE'),licenseText);fs.writeFileSync(path.join(root,'src/symbols.rs'),source);
fs.writeFileSync(path.join(dir,'provenance.json'),JSON.stringify({repository:'https://github.com/google/material-design-icons',revision,imported:new Date().toISOString().slice(0,10),license:'Apache-2.0',assets:fetched.map(a=>({file:a.file,url:a.url,bytes:a.bytes.length,sha256:crypto.createHash('sha256').update(a.bytes).digest('hex')}))},null,2));
// The generated file must pass cargo fmt --check in CI; fail loudly otherwise.
execFileSync('rustfmt',['--edition','2021',path.join(root,'src/symbols.rs')],{stdio:'inherit'});
console.log('Imported '+entries.length+' names from '+revision);
