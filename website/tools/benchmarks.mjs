import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import assert from 'node:assert/strict';
const data=JSON.parse(readFileSync(join(import.meta.dirname,'benchmark-data.json'),'utf8'));
const {models,counts,sources}=data;
const num=v=>`<span data-num>${v}</span>`;
const percentKeys=new Set(['conllChanged','devChanged','wikiFix','wikiChanged','wikiScore','fiction','casual']);
const words={'after guards':'Retesting','running':'Running','zip ready, pending upload':'Awaiting upload','pending upload':'Awaiting upload'};
const hasStatus=(state,keys)=>models.some(model=>Object.entries(model.results).some(([key,v])=>words[v]===state&&(!keys||keys.includes(key))));
const earlier=models.some(m=>m.id==='12b'&&m.results.seconds.includes('earlier figure'));
const retest='We’re retesting Nitpicky after changes to how it preserves meaning.';
const pendingInfo=[
 hasStatus('Retesting')&&retest,
 hasStatus('Running')&&'“Running” marks an unfinished test.',
 hasStatus('Awaiting upload')&&'“Awaiting upload” means the test predictions are ready for Codabench.'
].filter(Boolean).join(' ');
const value=(key,v)=>{
 if(words[v])return `<span class="pending" title="${words[v]}">${words[v]}</span>`;
 if(key==='download'||key==='seconds')return v.replace(/ \(.*\)$/,'').replace(/\d+(?:\.\d+)?/,s=>num(s)+(key==='seconds'?' s':''));
 const detail=v.match(/^([\d.]+) \(([\d.]+), ([\d.]+)\)$/);
 if(detail)return `${num(detail[1])}<small>P&nbsp;${num(detail[2])}% · R&nbsp;${num(detail[3])}%</small>`;
 if(!/^-?\d+(\.\d+)?%?$/.test(v))throw Error('Unrecognized score: '+v);
 return num(v.replace(/%$/,''))+(percentKeys.has(key)?'%':'')
};
// Drawn arrows, never the font's. up/down also say which way is better.
export const arrowIcon=(d,size=16)=>`<svg class="arrow" aria-hidden="true" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="${d}"/></svg>`;
const up=arrowIcon('M12 19V5m-7 7 7-7 7 7')+'<span class="sr"> (higher is better)</span>',down=arrowIcon('M12 5v14m7-7-7 7-7-7')+'<span class="sr"> (lower is better)</span>';
// The arrow stays on the line of the last word.
const better=label=>/[+-]$/.test(label)?label.slice(0,-1).replace(/\S+$/,word=>`<span class="dir">${word}${label.endsWith('+')?up:down}</span>`):label;
// Every table runs from the best model to the worst on its first score (rank).
const once='Each system is scored on this set only once.';
const tables={
 conll:{title:'CoNLL-2014',cols:{conll:'F<sub>0.5</sub>+'},desc:`Student essays, corrected by two annotators.`,refs:[1,2]},
 bea:{title:'BEA-2019',cols:{beaTest:'Test F<sub>0.5</sub>+',devChanged:'Correct sentences changed-'},desc:`Codabench scores the test set. The last column comes from the development set: how often each model edited the ${num(counts.dev)} sentences the annotators left alone. P is precision and R is recall.`,refs:[0,2]},
 wiki:{title:'Wikipedia edits',cols:{wikiScore:'Score+',wikiFix:'Editor’s fix matched+',wikiChanged:'Correct sentences changed-'},desc:`We tested ${num(counts.wiki)} sentences from recent Wikipedia edits. Editors corrected ${num(counts.corrected)} and left ${num(counts.untouched)} alone. Each edited sentence has one accepted fix, so the test can miss other valid corrections. Unneeded changes lower the score. ${once}`,refs:[8]},
 web:{title:'Web writing',cols:{cweb:'CWEB test F<sub>0.5</sub>+',gmeg:'GMEG test F<sub>0.5</sub>+'},desc:`P is precision and R is recall. ${once} Nitpicky’s models also learned from ${num('4,655')} other CWEB sentences, which helps them on that test.`,refs:[3,4]},
 voice:{title:'Fiction and casual writing',cols:{fiction:'Fiction changed-',casual:'Casual writing changed-'},desc:`We checked how often each model changed a deliberate writing choice in ${num(counts.fiction)} sentences from fiction and ${num(counts.casual)} casual sentences. We ignored spacing changes and added commas.`,refs:[8]},
 speed:{title:'Downloads and speed',cols:{download:'Download',seconds:'Per sentence-'},desc:'Nitpicky’s size and time are for the whole app. Time per sentence doesn’t include loading the model.',note:`Tested with ${data.machine}, using ${num(data.threads)} threads. Nitpicky’s times are medians of ${num(data.runs)} runs${earlier?', except 12B, which we measured earlier':''}. The other models ran the first ${num(data.samples)} CoNLL-2014 sentences.`,refs:[1]}
};
const labels=['BEA-2019','CoNLL-2014','ERRANT','CWEB','GMEG','GECToR','T5-large','CoEdIT','Nitpicky’s test sets'];
const refOf={coedit:7,t5:6};
function modelName(model){
 const name=model.ours?'Nitpicky '+model.name:model.name;
 const ref=refOf[model.id]??5;
 return `${!model.ours?`<a href="#ref-${ref}">${name}</a>`:name}${model.ours?`<small>${model.app?'Whole app':'Model only'}</small>`:model.label?`<small>${model.label}</small>`:''}`
}
// Our four rows come twice, as the whole app and as the model alone; one switch above the first table shows one set in all of them (site.js). The outside models are always there.
const views=['Our rows show the whole app, with its filters, spelling and rules. The others are models on their own.','Every row is one model on its own, with nothing added.'];
const view=`<div class="view"><button type="button" role="switch" aria-checked="true"><i aria-hidden="true"></i>Whole Nitpicky app</button><p>${views.map(t=>`<span>${t}</span>`).join('')}</p></div>`;
const scored=(m,id)=>(m.results[rankOf(id)]??'not run')!=='not run',rankOf=id=>Object.keys(tables[id].cols).find(key=>/[+-]$/.test(tables[id].cols[key]));
const both=id=>models.some(m=>m.ours&&!m.app&&scored(m,id));
function table(id){
 const {title,cols}=tables[id],rank=rankOf(id),sign=cols[rank].endsWith('+')?-1:1;
 const order=m=>words[m.results[rank]]?1e9:sign*parseFloat(m.results[rank]);
 const row=m=>`<tr${m.ours?' class="ours"':''}><th scope="row">${modelName(m)}</th>${Object.keys(cols).map(key=>`<td data-model="${m.id}" data-metric="${key}">${value(key,m.results[key])}</td>`).join('')}</tr>`;
 const body=(name,inside)=>`<tbody class="${name}">${models.filter(m=>scored(m,id)&&(!m.ours||inside(m))).sort((a,b)=>order(a)-order(b)).map(row).join('\n')}</tbody>`;
 return `<table class="matrix metrics${Object.keys(cols).length>1?' wide':''}" data-table="${id}"><caption class="sr">${title}</caption>
 <thead><tr><th scope="col">Model</th>${Object.entries(cols).map(([key,s])=>`<th scope="col"${key===rank?` aria-sort="${sign<0?'descending':'ascending'}"`:''}>${better(s)}</th>`).join('')}</tr></thead>
 ${both(id)?body('app',m=>m.app)+'\n '+body('alone',m=>!m.app):body('app',m=>m.app).replace(' class="app"','')}</table>`;
}
// The home page's table: one row a model, as the app runs it.
const notes={light:'The smallest download',standard:'What you get unless you change it',thorough:'For 16 GB of memory and up','12b':'In the Windows app only'};
export const sizes='\n'+models.filter(m=>m.app).map(m=>{
 const [score]=value('beaTest',m.results.beaTest).split('<small>');
 return `    <tr${m.id==='standard'?' class="default"':''}><th scope="row">${m.name} <small>${notes[m.id]}</small></th><td>${value('download',m.results.download).replace('about ','')}</td><td>${m.memory}</td><td>${value('seconds',m.results.seconds)}</td><td>${score}</td></tr>`
}).join('\n')+'\n   ';
const linkTitles=['Shared task and data','Codabench leaderboard','Shared task and data','Scorer','CWEB data','GMEG data','Code and checkpoints','GECToR port','Reproductions','T5-large checkpoint','CoEdIT checkpoint'];
let cursor=0;
const repo='https://github.com/nitpicky-app/nitpicky-research/blob/main/';
const refs=sources.map((line,i)=>{
 const desc=line.slice(line.indexOf(': ')+2).replace(/https?:\/\/[^\s)]+/g,url=>{
  const dot=url.endsWith('.');
  return `<a href="${dot?url.slice(0,-1):url}">${linkTitles[cursor++]||url}</a>${dot?'.':''}`
 }).replace(/\x60(nitpicky_data\/\w+\.py)\x60/g,(_,path)=>`<a href="${repo+path}">${path}</a>`);
 return `<li id="ref-${i}"><h3>${labels[i]}</h3><p>${desc}</p></li>`
}).join('');
const parts=Object.entries(tables).map(([id,t])=>[id,t.title,`<p>${t.desc}</p>${table(id)}<p class="source-line">Sources ${t.refs.map(i=>`<a href="#ref-${i}">${labels[i]}</a>`).join(' · ')}</p>${t.note?`<p class="small-note">${t.note}</p>`:''}`]);
const part=([id,title,html])=>`<section id="${id}"><h2>${title}</h2>${html}</section>`;
// What the page says first. It has to stay true of the tables under it, all as the whole app.
const main=(m,key)=>parseFloat(m.results[key]),app=id=>models.find(m=>m.app&&m.id===id),outside=models.filter(m=>!m.ours),lower=new Set(['fiction','casual']);
const best=(m,key,others)=>others.filter(o=>!Number.isNaN(main(o,key))).every(o=>lower.has(key)?main(m,key)<main(o,key):main(m,key)>main(o,key));
const field=m=>[...outside,...models.filter(o=>o.app&&o!==m)];
for(const key of ['conll','beaTest','cweb','gmeg','fiction','casual'])assert(best(app('12b'),key,field(app('12b'))),'the 12B is no longer best on '+key);
assert(Math.abs(main(app('12b'),'wikiScore')-main(app('standard'),'wikiScore'))<=1,'on Wikipedia edits the 12B and Standard are no longer level');
for(const key of ['wikiScore','cweb','gmeg'])assert(best(app('standard'),key,outside),'Standard no longer beats the outside models on '+key);
for(const key of ['conll','beaTest'])assert(!best(app('standard'),key,outside),'Standard no longer trails on '+key);
export const detail=`<div class="mast"><a class="more" href="index.html">${arrowIcon('M19 12H5m7 7-7-7 7-7',20)}Back to Nitpicky</a><h1>Benchmarks</h1>
 <p class="result">Inside the app, Nitpicky 12B has the best score on every test here except Wikipedia edits, where our four models are within a point of each other. Standard, the model you start with, beats the outside models on Wikipedia edits and web writing, and trails some of them on CoNLL-2014 and BEA-2019.</p>
 <p>We test every model on the same sentences. Nitpicky’s rows start as the whole app, which is what you get when you install it: filters, spelling fixes, rules and smaller models work around the main one. The outside models have no app around them, so for a like-for-like comparison, turn the switch off. Then every row is the raw output of one model.</p>
 <p>F<sub>0.5</sub> gives more weight to accuracy than to finding every mistake. An up arrow means higher is better, and a down arrow means lower is better. We use ERRANT to score CoNLL-2014. Official CoNLL results use a different scorer, M2.</p>
 ${pendingInfo?'<p>'+pendingInfo+'</p>':''}
 <nav class="jump" aria-label="Benchmark sections">${parts.map(([id,title])=>`<a href="#${id}">${title}</a>`).join('')}<a href="#references">Sources</a></nav></div>
 <div class="tests">${view}${parts.filter(([id])=>both(id)).map(part).join('')}</div>${parts.filter(([id])=>!both(id)).map(part).join('')}
 <section id="references"><h2>Sources</h2><ol class="references">${refs}</ol></section>`;
