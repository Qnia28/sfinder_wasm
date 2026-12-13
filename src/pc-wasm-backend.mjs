import { retryableLoader } from "./promise-utils.mjs";
import { wasmU32, bytesFor } from "./pc-wasm-abi.mjs";
import { enumerationMethods } from "./pc-wasm-enumeration.mjs";
import { coverMethods } from "./pc-wasm-cover.mjs";

export const loadWasmModule = retryableLoader(async () => {
  const wasm = await bytesFor(new URL("../wasm/pc_wasm.wasm", import.meta.url));
  return WebAssembly.compile(wasm);
});

const loadWasmExports = retryableLoader(async () => {
  const module = await loadWasmModule();
  const instance = await WebAssembly.instantiate(module, {});
  return instance.exports;
});

const loadLegalPackBytes = retryableLoader(() =>
  bytesFor(new URL("../wasm/legal_boards_4.lgb", import.meta.url)));

export const loadWasmAssets = retryableLoader(async () => {
  const [exports, legal] = await Promise.all([loadWasmExports(), loadLegalPackBytes()]);
  return { exports, legal };
});

export function resetPcWasmInstance() {
  loadWasmExports.reset();
  loadWasmAssets.reset();
}

// Reuse only the small stage-8/9/10 portion of an existing legal asset in tall
// solvers. The returned pack follows the original LGB format and validation.
function tailLegalPack(bytes) {
  if (!(bytes instanceof Uint8Array) || bytes.length < 5) return bytes;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (String.fromCharCode(...bytes.subarray(0,4)) !== 'LGB2') return bytes;
  let offset=5;const stages=[],oracles=[];
  for(let i=0;i<bytes[4];i++) {
    if(offset+5>bytes.length)return bytes;
    const start=offset,stage=bytes[offset],length=view.getUint32(offset+1,true);offset+=5+length;
    if(offset>bytes.length)return bytes;
    if(stage>=8)stages.push(bytes.subarray(start,offset));
  }
  if(offset>=bytes.length)return bytes;
  const count=bytes[offset++];
  for(let i=0;i<count;i++) {
    if(offset+6>bytes.length)return bytes;
    const start=offset,length=view.getUint32(offset+2,true);offset+=6+length;
    if(offset>bytes.length)return bytes;
    oracles.push(bytes.subarray(start,offset));
  }
  if(offset!==bytes.length)return bytes;
  const result=new Uint8Array(6+stages.concat(oracles).reduce((n,b)=>n+b.length,0));
  result.set(bytes.subarray(0,4));result[4]=stages.length;offset=5;
  for(const part of stages){result.set(part,offset);offset+=part.length}
  result[offset++]=oracles.length;
  for(const part of oracles){result.set(part,offset);offset+=part.length}
  return result;
}

export class WasmPcSolver {
  constructor(exports, height, legalBytes = null) {
    this.e = exports;
    this.ptr = exports.solver_new(height);
    this.height = height;
    if (!this.ptr) throw new Error(`unsupported height ${height}`);
    if (height >= 4 && legalBytes) {
      try {
        this.loadLegal(height > 4 ? tailLegalPack(legalBytes) : legalBytes);
      } catch (error) {
        if (!(error instanceof WebAssembly.RuntimeError)) this.close();
        throw error;
      }
    }
  }

  loadLegal(bytes) {
    const pointer = wasmU32(this.e.wasm_alloc(bytes.length));
    try {
      new Uint8Array(this.e.memory.buffer, pointer, bytes.length).set(bytes);
      if (!this.e.solver_load_legal_pack(this.ptr, pointer, bytes.length)) {
        throw new Error("invalid legal-board pack");
      }
    } finally {
      this.e.wasm_dealloc(pointer, bytes.length);
    }
  }

  // The tables stay valid in this solver after the donor is closed.
  shareLegalFrom(donor) {
    if (!this.ptr || !donor?.ptr || this.e !== donor.e || !this.e.solver_share_legal
      || !this.e.solver_share_legal(this.ptr, donor.ptr)) {
      throw new Error("failed to share legal tables");
    }
  }

  legalCount(stage) { return wasmU32(this.e.solver_legal_count(this.ptr, stage)); }
  legalPackVersion() { return wasmU32(this.e.solver_legal_pack_version?.(this.ptr) ?? 0); }
  legalMemoryBytes() { return wasmU32(this.e.solver_legal_memory_bytes?.(this.ptr) ?? 0); }
  stage8OracleEntries() { return wasmU32(this.e.solver_stage8_oracle_entries?.(this.ptr) ?? 0); }
  stage9OracleEntries() { return wasmU32(this.e.solver_stage9_oracle_entries?.(this.ptr) ?? 0); }

  stats() {
    return {
      nodes: Number(this.e.solver_nodes(this.ptr)),
      reconstructionVisits: Number(this.e.solver_reconstruction_stat?.(this.ptr, 0) ?? 0),
      reconstructionSkipped: Number(this.e.solver_reconstruction_stat?.(this.ptr, 1) ?? 0),
      cacheHits: Number(this.e.solver_cache_hits(this.ptr)),
      cacheMisses: Number(this.e.solver_cache_misses(this.ptr)),
      legalRejects: Number(this.e.solver_legal_rejects(this.ptr)),
      cacheEntries: wasmU32(this.e.solver_cache_entries?.(this.ptr) ?? 0),
      cacheEstimatedBytes: wasmU32(this.e.solver_cache_estimated_bytes?.(this.ptr) ?? 0),
      cacheEvictions: Number(this.e.solver_cache_evictions?.(this.ptr) ?? 0n),
    };
  }

  close() {
    if (this.ptr) {
      this.e.solver_free(this.ptr);
      this.ptr = 0;
    }
  }

  withProbabilitySession(callback) {
    if (!this.e.solver_probability_session) return callback();
    this.e.solver_probability_session(this.ptr, 1);
    try { return callback(); } finally { this.e.solver_probability_session(this.ptr, 0); }
  }

  probabilityStats() {
    const read = kind => Number(this.e.solver_probability_stat?.(this.ptr, kind) ?? 0);
    return { geometryPaths: read(0), languageNodes: read(1), budgetFallback: read(2) !== 0, requestDagHits: read(3), requestDagBytes: read(4) };
  }
  setPlacementCacheBudget(bytes) {
    if (!Number.isInteger(bytes) || bytes < 1024 || bytes > 256 * 1024 * 1024) {
      throw new Error("placement cache budget must be an integer from 1024 to 268435456 bytes");
    }
    if (!this.e.solver_set_cache_budget) throw new Error("WASM does not support placement cache budgets");
    this.e.solver_set_cache_budget(this.ptr, bytes);
  }
}

Object.assign(WasmPcSolver.prototype, enumerationMethods, coverMethods);

// Only tall solvers take a donor: they never read stage 7, while a 4-line
// solver given a tail-only donor would silently lose its stage-7 table.
export async function createWasmSolver(height = 4, { legal = true, legalDonor = null } = {}) {
  if (height < 4 || !legal) return new WasmPcSolver(await loadWasmExports(), height);
  if (height > 4 && legalDonor?.ptr) {
    const solver = new WasmPcSolver(legalDonor.e, height);
    try {
      solver.shareLegalFrom(legalDonor);
    } catch (error) {
      if (!(error instanceof WebAssembly.RuntimeError)) solver.close();
      throw error;
    }
    return solver;
  }
  const assets = await loadWasmAssets();
  return new WasmPcSolver(assets.exports, height, assets.legal);
}

// Matrix-only min-cover workers do not touch board height or legal tables.
export function createCoverWasmSolver(exports) {
  return new WasmPcSolver(exports, 4);
}
