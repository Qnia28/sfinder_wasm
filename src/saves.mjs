import{lastBagInfo}from'./pattern.mjs';
import{popcount}from'./board.mjs';
import{MASK_PIECES}from'./tiling.mjs';
import { TETRIS_DISPLAY_ORDER } from './piece-order.mjs';

const ORDER=TETRIS_DISPLAY_ORDER;
const PIECE_BIT=Object.fromEntries([...ORDER].map((p,i)=>[p,1<<i]));
const ORDER_INDEX=Object.fromEntries([...ORDER].map((p,i)=>[p,i]));
const SOLUTION_INDEX=Object.fromEntries([...MASK_PIECES].map((p,i)=>[p,i]));
const expressionTables=new Map();
const exactExpressionPredicates=new Map();
const bagInfoCache=new Map();
const predicateMemos=new WeakMap();
const GLOBAL_CACHE_LIMIT=512,MEMO_CACHE_LIMIT=256,MAX_RETAINED_KEY_CHARS=4096;

function retainBounded(map,key,value,limit=GLOBAL_CACHE_LIMIT){
  if(typeof key==='string'&&key.length>MAX_RETAINED_KEY_CHARS)return;
  if(!map.has(key)&&map.size>=limit)map.delete(map.keys().next().value);
  map.set(key,value);
}

// Diagnostic snapshots are explicit, never scanned on a normal evaluation.
export function saveCacheSnapshot(predicate){
  const describe=map=>{
    let keyChars=0,maxKeyChars=0;
    for(const key of map.keys())if(typeof key==='string'){
      keyChars+=key.length;maxKeyChars=Math.max(maxKeyChars,key.length);
    }
    return{entries:map.size,keyChars,maxKeyChars};
  };
  return{
    expressionTables:describe(expressionTables),
    exactExpressionPredicates:describe(exactExpressionPredicates),
    bagInfoCache:describe(bagInfoCache),
    memo:predicateMemos.has(predicate)?describe(predicateMemos.get(predicate)):null,
  };
}

export const tetrisSort=s=>[...new Set(s)].sort((a,b)=>ORDER.indexOf(a)-ORDER.indexOf(b)).join('');
export const tetrisSortExact=s=>[...s].sort((a,b)=>ORDER.indexOf(a)-ORDER.indexOf(b)).join('');

function resolveBagInfo(analysis){
  if(typeof analysis==='string'){
    let info=bagInfoCache.get(analysis);
    if(!info){info=lastBagInfo(analysis);retainBounded(bagInfoCache,analysis,info)}
    return info;
  }
  if(analysis?.pieces instanceof Set&&Number.isInteger(analysis.drawCount))return analysis;
  if(analysis?.lastBag?.pieces instanceof Set)return analysis.lastBag;
  throw new Error('missing last-bag metadata for save analysis');
}


export function prepareQueuePieceCounts(queue){
  const counts=new Uint32Array(7);
  for(const piece of queue){const index=ORDER_INDEX[piece];if(index!==undefined)counts[index]++}
  return counts;
}

export function prepareSolutionPieceCounts(solution){
  const counts=new Uint8Array(7);
  for(let oi=0;oi<7;oi++){
    const piece=ORDER[oi],si=SOLUTION_INDEX[piece];
    counts[oi]=si===undefined?0:popcount(solution.masks[si])/4;
  }
  return counts;
}

export function prepareSaveCase(queue,analysis){
  const{pieces,drawCount}=resolveBagInfo(analysis);
  let bagMask=0,drawnMask=0;
  for(const piece of pieces){const bit=PIECE_BIT[piece];if(bit)bagMask|=bit}
  const start=drawCount===0?0:Math.max(0,queue.length-drawCount);
  for(let i=start;i<queue.length;i++){const bit=PIECE_BIT[queue[i]];if(bit)drawnMask|=bit}
  return{queueCounts:prepareQueuePieceCounts(queue),baseSavedMask:bagMask&~drawnMask};
}

export function savedMaskPrepared(caseMeta,solutionCounts){
  let saved=caseMeta.baseSavedMask;
  for(let oi=0;oi<7;oi++)if(caseMeta.queueCounts[oi]>solutionCounts[oi])saved|=1<<oi;
  return saved&0x7f;
}

export function unusedPiecePrepared(queueCounts,solutionCounts){
  let saved=null,total=0;
  for(let oi=0;oi<7;oi++){
    const remaining=queueCounts[oi]-solutionCounts[oi];
    if(remaining<0)throw new Error(`solution uses more ${ORDER[oi]} pieces than queue provides`);
    if(remaining){total+=remaining;saved=ORDER[oi]}
  }
  if(total!==1)throw new Error(`expected exactly one saved piece, got ${total}`);
  return saved;
}

export function saveMaskToString(mask){let out='';for(let i=0;i<ORDER.length;i++)if(mask&(1<<i))out+=ORDER[i];return out}
export function saveStringToMask(save){let mask=0;for(const piece of save){const bit=PIECE_BIT[piece];if(bit)mask|=bit}return mask}

// Return the 7-bit save set directly.  Strings/Sets/Maps are only created at
// API boundaries now; the hot saves/minimals loops use this compact value.
export function savedMask(queue,solution,analysis){
  return savedMaskPrepared(prepareSaveCase(queue,analysis),prepareSolutionPieceCounts(solution));
}

export function savedString(queue,solution,analysis){return saveMaskToString(savedMask(queue,solution,analysis))}

function containsSubsequence(save,want){let i=0;for(const p of save){if(p===want[i])i++;if(i===want.length)return true}return want.length===0}
function evaluateSaveExpressionRaw(save,expr){
  expr=expr.trim();
  let depth=0,inRegex=false,inClass=false,and=-1;
  for(let i=0;i<expr.length-1;i++){
    const c=expr[i];
    if(inRegex){
      if(c==='\\')i++;
      else if(c==='[')inClass=true;
      else if(c===']')inClass=false;
      else if(c==='/'&&!inClass)inRegex=false;
    }else if(c==='/')inRegex=true;
    else if(c==='(')depth++;
    else if(c===')')depth--;
    else if(depth===0&&c==='|'&&expr[i+1]==='|')return evaluateSaveExpressionRaw(save,expr.slice(0,i))||evaluateSaveExpressionRaw(save,expr.slice(i+2));
    else if(depth===0&&and<0&&c==='&'&&expr[i+1]==='&')and=i;
  }
  if(and>=0)return evaluateSaveExpressionRaw(save,expr.slice(0,and))&&evaluateSaveExpressionRaw(save,expr.slice(and+2));
  if(expr.startsWith('!'))return!evaluateSaveExpressionRaw(save,expr.slice(1));
  if(expr.startsWith('(')&&expr.endsWith(')'))return evaluateSaveExpressionRaw(save,expr.slice(1,-1));
  if(expr.startsWith('/')&&expr.endsWith('/'))return new RegExp(expr.slice(1,-1)).test(save);
  const wanted=tetrisSort(expr.replace(/\^/g,''));
  const hit=containsSubsequence(save,wanted);
  return expr.startsWith('^')?!hit:hit;
}



// Legacy ezsaves `percent` evaluates an expression against the complete set of
// save outcomes available to one queue.  This is intentionally separate from
// compileSaveExpression(), whose scalar 7-bit predicate remains available for
// distinct-piece internal filters such as fifth; minimals uses exact multiplicity below.
export function savedCodePrepared(caseMeta,solutionCounts){
  return savedMultiplicityCodePrepared(caseMeta,solutionCounts);
}

export function saveCodeToString(code){
  return saveMultiplicityCodeToString(code);
}

export function savedStringPrepared(caseMeta,solutionCounts){
  return saveCodeToString(savedCodePrepared(caseMeta,solutionCounts));
}

// Minimals filters operate on one concrete solution at a time.  Unlike the
// historical 7-bit set mask, this code keeps the exact multiplicity of every
// saved tetromino. Keep the numeric fast path for 0..7 copies per piece;
// longer queue windows use a canonical string instead of truncating or failing.
// These opaque keys are shared by saves and minimals and must not be bit-decoded
// by callers; use saveMultiplicityCodeToString() / saveCodeToString().
export function savedMultiplicityCodePrepared(caseMeta,solutionCounts){
  let code=0;
  for(let oi=0;oi<7;oi++){
    const remaining=caseMeta.queueCounts[oi]-solutionCounts[oi];
    if(remaining<0)throw new Error(`solution uses more ${ORDER[oi]} pieces than queue provides`);
    const count=((caseMeta.baseSavedMask&(1<<oi))?1:0)+remaining;
    if(count>7){
      let exact='';
      for(let i=0;i<7;i++){
        const unused=caseMeta.queueCounts[i]-solutionCounts[i];
        if(unused<0)throw new Error(`solution uses more ${ORDER[i]} pieces than queue provides`);
        exact+=ORDER[i].repeat(unused+((caseMeta.baseSavedMask&(1<<i))?1:0));
      }
      return exact;
    }
    code|=count<<(oi*3);
  }
  return code;
}

export function saveMultiplicityCodeToString(code){
  if(typeof code==='string')return code;
  let out='';
  for(let oi=0;oi<7;oi++){
    const count=(code>>(oi*3))&7;
    if(count)out+=ORDER[oi].repeat(count);
  }
  return out;
}

// Queue-level save expressions are parsed independently from the scalar
// minimals/fifth predicate below.  The syntax tree represents the observable
// ezsaves percent behavior without reusing the historical Python parser's
// stack representation or control flow.
function tokenizeSaveOutcomeExpression(source){
  // Whitespace is insignificant only outside regex literals. In particular,
  // T I is one multiplicity atom, not two adjacent expressions.
  let normalized='',inRegex=false,escaped=false;
  for(const char of source){
    if(inRegex){
      normalized+=char;
      if(escaped)escaped=false;
      else if(char==='\\')escaped=true;
      else if(char==='/')inRegex=false;
    }else if(char==='/'){normalized+=char;inRegex=true}
    else if(!/\s/.test(char))normalized+=char;
  }
  source=normalized;
  const tokens=[];
  for(let index=0;index<source.length;){
    const char=source[index];
    if(/\s/.test(char)){index++;continue}
    if(/[TILJSZO]/.test(char)){
      let end=index+1;
      while(end<source.length&&/[TILJSZO]/.test(source[end]))end++;
      tokens.push({kind:'match',value:tetrisSortExact(source.slice(index,end))});
      index=end;
      continue;
    }
    if(char==='/'){
      let end=index+1;
      for(;end<source.length;end++){
        if(source[end]==='\\'){end++;continue}
        if(source[end]==='/')break;
      }
      if(end>=source.length)throw new SyntaxError("Wanted Saves: Missing ending '/' in regex queue");
      tokens.push({kind:'regex',value:source.slice(index+1,end)});
      index=end+1;
      continue;
    }
    if(char==='!'){tokens.push({kind:'not'});index++;continue}
    if(char==='^'){tokens.push({kind:'avoid'});index++;continue}
    if(char==='('){tokens.push({kind:'open'});index++;continue}
    if(char===')'){tokens.push({kind:'close'});index++;continue}
    if(char==='&'||char==='|'){
      if(source[index+1]!==char)throw new SyntaxError('Wanted Saves: Operator inputted incorrectly should be && or ||');
      tokens.push({kind:char==='&'?'and':'or'});
      index+=2;
      continue;
    }
    throw new SyntaxError(`Wanted Saves: Input has unknown character '${char}'`);
  }
  return tokens;
}

function parseSaveOutcomeSequence(tokens,cursor=0,nested=false){
  const terms=[];
  let complement=false,absenceTest=false,connector=null,expectOperand=true;
  while(cursor<tokens.length){
    const token=tokens[cursor];
    if(token.kind==='close'){
      if(!nested)throw new SyntaxError('Wanted Saves: Missing opening parentheses');
      if(expectOperand)throw new SyntaxError('Wanted Saves: Expected operand');
      return[{kind:'sequence',terms},cursor+1];
    }
    if(!expectOperand){
      if(token.kind!=='and'&&token.kind!=='or')throw new SyntaxError('Wanted Saves: Expected && or ||');
      connector=token.kind;expectOperand=true;cursor++;continue;
    }
    if(token.kind==='not'){absenceTest=!absenceTest;cursor++;continue}
    if(token.kind==='avoid'){complement=!complement;cursor++;continue}
    if(token.kind==='and'||token.kind==='or')throw new SyntaxError('Wanted Saves: Expected operand');

    let expression;
    if(token.kind==='open'){
      [expression,cursor]=parseSaveOutcomeSequence(tokens,cursor+1,true);
    }else if(token.kind==='match'||token.kind==='regex'){
      expression=token;
      cursor++;
    }else{
      throw new SyntaxError('Wanted Saves: Invalid save expression');
    }
    terms.push({expression,complement,absenceTest,connector});
    expectOperand=false;
    // Prefix modifiers bind to this atom/group only, never to a later term.
    complement=false;
    absenceTest=false;
    connector=null;
  }
  if(nested)throw new SyntaxError('Wanted Saves: Missing closing parentheses');
  if(expectOperand)throw new SyntaxError('Wanted Saves: Expected operand');
  return[{kind:'sequence',terms},cursor];
}

function compileSaveOutcomeAst(source){
  const tokens=tokenizeSaveOutcomeExpression(source);
  return parseSaveOutcomeSequence(tokens)[0];
}

function matchOutcomeAtom(allSaves,node){
  const matched=new Set();
  if(node.kind==='regex'){
    // Keep invalid-regex errors at first evaluation, not AST compilation.
    const re=node.regex??=new RegExp(node.value);
    for(const save of allSaves)if(re.test(save))matched.add(save);
    return matched;
  }
  for(const save of allSaves){
    let wantedIndex=0;
    for(const piece of save){
      if(wantedIndex===node.value.length)break;
      if(piece===node.value[wantedIndex])wantedIndex++;
    }
    if(wantedIndex===node.value.length)matched.add(save);
  }
  return matched;
}

function unionSets(left,right){return new Set([...left,...right])}
function complementSet(universe,subset){
  const result=new Set();
  for(const value of universe)if(!subset.has(value))result.add(value);
  return result;
}

function evaluateSaveOutcomeAst(allSaves,node){
  if(node.kind==='match'||node.kind==='regex')return matchOutcomeAtom(allSaves,node);
  let current=new Set();
  for(const term of node.terms){
    let matched=evaluateSaveOutcomeAst(allSaves,term.expression);
    if(term.complement)matched=complementSet(allSaves,matched);
    if(term.absenceTest)matched=matched.size?new Set():new Set(allSaves);
    if(term.connector==='and')current=current.size&&matched.size?unionSets(current,matched):new Set();
    else if(term.connector==='or')current=unionSets(current,matched);
    else current=matched;
  }
  return current;
}

function evaluateSaveOutcomeAstScalar(save,node){
  if(node.kind==='regex'){const re=node.regex??=new RegExp(node.value);return re.test(save)}
  if(node.kind==='match')return containsSubsequence(save,node.value);
  // Scalar predicates retain AND-before-OR precedence. The queue-level
  // evaluator above deliberately folds mixed connectors left-to-right.
  let current=false,disjunction=false;
  for(const term of node.terms){
    let matched=evaluateSaveOutcomeAstScalar(save,term.expression);
    if(term.complement)matched=!matched;
    if(term.absenceTest)matched=!matched;
    if(term.connector==='and')current=current&&matched;
    else if(term.connector==='or'){disjunction=disjunction||current;current=matched}
    else current=matched;
  }
  return disjunction||current;
}

export function parseSaveExpressionSpec(value){
  const raw=String(value??'').trim();
  let hash=-1,inRegex=false,escaped=false;
  for(let index=0;index<raw.length;index++){
    const char=raw[index];
    if(escaped){escaped=false;continue}
    if(char==='\\'){escaped=true;continue}
    if(char==='/'){inRegex=!inRegex;continue}
    if(char==='#'&&!inRegex){hash=index;break}
  }
  const expression=(hash<0?raw:raw.slice(0,hash)).trim();
  const alias=hash<0?null:raw.slice(hash+1).trim();
  if(!expression)throw new SyntaxError('Wanted Saves: Empty save expression');
  return{raw,expression,alias,label:alias||expression};
}

function compileMatchCodeChecks(value){
  const counts=new Uint8Array(7);
  for(let i=0;i<value.length;i++){
    const oi=ORDER_INDEX[value[i]];
    if(oi===undefined)return null;
    if(++counts[oi]>7)return false;
  }
  const reqs=[];
  for(let oi=0;oi<7;oi++){
    if(counts[oi]>0)reqs.push([oi*3,counts[oi]]);
  }
  if(reqs.length===0)return()=>true;
  if(reqs.length===1){const[s0,m0]=reqs[0];return code=>((code>>>s0)&7)>=m0}
  if(reqs.length===2){const[s0,m0]=reqs[0],[s1,m1]=reqs[1];return code=>((code>>>s0)&7)>=m0&&((code>>>s1)&7)>=m1}
  return code=>{
    for(let i=0;i<reqs.length;i++)if(((code>>>reqs[i][0])&7)<reqs[i][1])return false;
    return true;
  };
}

function compileNumericScalarAst(node){
  if(node.kind==='regex')return null;
  if(node.kind==='match'){
    const fn=compileMatchCodeChecks(node.value);
    return fn===false?()=>false:fn;
  }
  const terms=[];
  for(const term of node.terms){
    const run=compileNumericScalarAst(term.expression);
    if(!run)return null;
    terms.push({run,complement:term.complement,absenceTest:term.absenceTest,connector:term.connector});
  }
  if(terms.length===1){
    const t=terms[0];
    const flip=t.complement!==t.absenceTest;
    return flip?code=>!t.run(code):t.run;
  }
  return code=>{
    let current=false,disjunction=false;
    for(let i=0;i<terms.length;i++){
      const term=terms[i];
      let matched=term.run(code);
      if(term.complement)matched=!matched;
      if(term.absenceTest)matched=!matched;
      if(term.connector==='and')current=current&&matched;
      else if(term.connector==='or'){disjunction=disjunction||current;current=matched}
      else current=matched;
    }
    return disjunction||current;
  };
}

// Fast uncached numeric multiplicity filter for compact minimals hot paths.
// Falls back to the cached string/regex filter when regex or count>7 strings occur.
export function compileMinimalsFastSaveFilter(expr){
  const raw=String(expr??'').trim();
  if(!raw||raw.toUpperCase()==='ALL')return null;
  const{expression}=parseSaveExpressionSpec(raw);
  const ast=compileSaveOutcomeAst(expression);
  const fastNum=compileNumericScalarAst(ast);
  const fallback=compileMinimalsSaveFilter(raw);
  if(!fastNum)return fallback;
  return code=>typeof code==='number'?fastNum(code):fallback(code);
}

// Queue-level boolean evaluator over a queue's outcome codes array. Uses a
// 31-bit mask with zero Set allocations when outcomes.length <= 31 and avoids
// string conversion on non-regex atoms while keeping lazy regex error timing.
export function compileSaveOutcomeCodePredicate(expr){
  const{expression}=parseSaveExpressionSpec(expr);
  const ast=compileSaveOutcomeAst(expression);
  const compile=node=>{
    if(node.kind==='regex'){
      return(codes,toString)=>{
        const re=node.regex??=new RegExp(node.value);
        let mask=0;
        for(let i=0;i<codes.length;i++)if(re.test(toString(codes[i])))mask|=1<<i;
        return mask;
      };
    }
    if(node.kind==='match'){
      const numCheck=compileMatchCodeChecks(node.value);
      const want=node.value;
      return(codes,toString)=>{
        let mask=0;
        for(let i=0;i<codes.length;i++){
          const c=codes[i];
          const hit=typeof c==='number'
            ?(numCheck===false?false:numCheck?numCheck(c):containsSubsequence(toString(c),want))
            :containsSubsequence(c,want);
          if(hit)mask|=1<<i;
        }
        return mask;
      };
    }
    const terms=node.terms.map(term=>({
      run:compile(term.expression),
      complement:term.complement,
      absenceTest:term.absenceTest,
      connector:term.connector,
    }));
    return(codes,toString,universe)=>{
      let current=0;
      for(let i=0;i<terms.length;i++){
        const term=terms[i];
        let matched=term.run(codes,toString,universe);
        if(term.complement)matched=universe&~matched;
        if(term.absenceTest)matched=matched?0:universe;
        if(term.connector==='and')current=current&&matched?current|matched:0;
        else if(term.connector==='or')current|=matched;
        else current=matched;
      }
      return current;
    };
  };
  const runMask=compile(ast);
  return(codes,toString)=>{
    const n=codes.length;
    if(n<=31){
      const universe=n===31?0x7fffffff:(1<<n)-1;
      return runMask(codes,toString,universe)!==0;
    }
    const set=new Set();
    for(let i=0;i<n;i++)set.add(toString(codes[i]));
    return evaluateSaveOutcomeAst(set,ast).size>0;
  };
}

export function compileSaveOutcomeExpression(expr){
  const{expression}=parseSaveExpressionSpec(expr);
  const ast=compileSaveOutcomeAst(expression);
  return allSaves=>evaluateSaveOutcomeAst(allSaves,ast);
}

// Internal fixed-dictionary evaluator. Bits identify COMPLETE save strings, not
// piece kinds: e.g. T and TT occupy different bits. Keep the queue-level AST.
export function compileSaveOutcomeMaskExpression(expr){
  const{expression}=parseSaveExpressionSpec(expr);
  const ast=compileSaveOutcomeAst(expression);
  return outcomes=>{
    const values=[...outcomes];
    if(values.length>31||new Set(values).size!==values.length)throw new RangeError('expected at most 31 distinct save outcomes');
    const compile=node=>{
      if(node.kind==='match'||node.kind==='regex'){
        let matches;
        return universe=>{
          if(matches===undefined){
            // Lazy even for an empty universe: preserve invalid-regex timing.
            const subset=matchOutcomeAtom(new Set(values),node);
            matches=0;
            for(let i=0;i<values.length;i++)if(subset.has(values[i]))matches|=1<<i;
          }
          return universe&matches;
        };
      }
      const terms=node.terms.map(term=>({...term,run:compile(term.expression)}));
      return universe=>{
        let current=0;
        for(const term of terms){
          let matched=term.run(universe);
          if(term.complement)matched=universe&~matched;
          if(term.absenceTest)matched=matched?0:universe;
          if(term.connector==='and')current=current&&matched?current|matched:0;
          else if(term.connector==='or')current|=matched;
          else current=matched;
        }
        return current;
      };
    };
    return compile(ast);
  };
}

export function evaluateSaveOutcomeExpression(allSaves,expr){
  return compileSaveOutcomeExpression(expr)(allSaves).size>0;
}

// Compatibility exports retained for callers that adopted the 2.3 WIP names.
export const compileLegacySaveSetExpression=compileSaveOutcomeExpression;
export const evaluateLegacySaveSetExpression=evaluateSaveOutcomeExpression;

export function compareExactSaveStrings(a,b){
  const aa=[...a].map(p=>ORDER_INDEX[p]??99),bb=[...b].map(p=>ORDER_INDEX[p]??99);
  const n=Math.min(aa.length,bb.length);
  for(let i=0;i<n;i++)if(aa[i]!==bb[i])return aa[i]-bb[i];
  return aa.length-bb.length||a.localeCompare(b);
}

// Compile the single-solution predicate used by minimals.  The parser is shared
// with the independently implemented queue-level evaluator, but evaluation is
// scalar: one exact save multiset in, one boolean out.  Results are memoized by
// compact multiplicity code so broad pattern paths do not allocate strings for
// repeated states.
export function compileMinimalsSaveFilter(expr){
  const raw=String(expr??'').trim();
  if(!raw||raw.toUpperCase()==='ALL')return null;
  const{expression}=parseSaveExpressionSpec(raw);
  let predicate=exactExpressionPredicates.get(expression);
  if(predicate)return predicate;
  const ast=compileSaveOutcomeAst(expression);
  const cache=new Map();
  predicate=code=>{
    let value=cache.get(code);
    if(value!==undefined)return value;
    value=evaluateSaveOutcomeAstScalar(saveMultiplicityCodeToString(code),ast);
    retainBounded(cache,code,value,MEMO_CACHE_LIMIT);
    return value;
  };
  predicateMemos.set(predicate,cache);
  retainBounded(exactExpressionPredicates,expression,predicate);
  return predicate;
}

export function compileExactSaveExpression(expr){
  return compileMinimalsSaveFilter(expr)??(()=>true);
}

// Save sets have only 2^7 possible values.  Compile each expression once and
// evaluate all future solutions with one 7-bit table lookup.
export function compileSaveExpression(expr){
  const raw=String(expr??'').trim();
  if(raw.toUpperCase()==='ALL')return new Uint8Array(128).fill(1);
  const key=raw.includes('#')?parseSaveExpressionSpec(raw).expression:raw;
  let table=expressionTables.get(key);
  if(table)return table;
  table=new Uint8Array(128);
  for(let mask=0;mask<128;mask++)table[mask]=evaluateSaveExpressionRaw(saveMaskToString(mask),key)?1:0;
  retainBounded(expressionTables,key,table);
  return table;
}

// Keep the public string evaluator compatible while routing canonical Tetris
// save strings through the same precompiled truth table used by hot paths.
export function evaluateSaveExpression(save,expr){return!!compileSaveExpression(expr)[saveStringToMask(tetrisSort(save))]}
export function evaluateSaveMask(mask,expr){return!!compileSaveExpression(expr)[mask&0x7f]}
export function filterSolutionsForSave(queue,solutions,analysis,wanted){const table=compileSaveExpression(wanted);return solutions.filter(s=>!!table[savedMask(queue,s,analysis)])}
export function queueCanSave(queue,solutions,analysis,wanted){const table=compileSaveExpression(wanted);return solutions.some(s=>!!table[savedMask(queue,s,analysis)])}
