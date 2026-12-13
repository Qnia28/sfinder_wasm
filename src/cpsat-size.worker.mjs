import {CPSAT_SIZE_PARAMETERS, assertCpsatSupported} from './cpsat-size-solver.mjs';
import {attachWorkerEndpoint, isNodeRuntime, serializeWorkerError} from './worker-bridge.mjs';
async function run(kernel) {
  let api, message;
  try {
    assertCpsatSupported();
    const nodeApi = './vendor/ortools/node/cp-sat.js';
    api = isNodeRuntime ? await import(/* @vite-ignore */ nodeApi) : await import('./vendor/ortools/browser/cp-sat.js');
    const {CpModel, CpSolver, LinearExpr} = api;
    const model = new CpModel();
    const x = kernel.solutionIds.map((_, i) => model.newBoolVar('x' + i));
    for (const row of kernel.cases) model.add(LinearExpr.sum(row.map(i => x[i])).ge(1));
    model.minimize(LinearExpr.sum(x));
    const cp = new CpSolver();
    const status = cp.statusName(await cp.solve(model, {...CPSAT_SIZE_PARAMETERS, executor: 'direct'}));
    if (status !== 'OPTIMAL' || cp.bestObjectiveBound() !== cp.objectiveValue()) throw new Error('CP-SAT did not prove OPTIMAL: ' + status);
    const local = x.flatMap((v, i) => cp.value(v) ? [i] : []);
    if (local.length !== cp.objectiveValue()) throw new Error('CP-SAT witness/objective mismatch');
    const selected = [...kernel.forced, ...local.map(i => kernel.solutionIds[i])];
    message = {result: {count: selected.length, selected, backend: 'cpsat', status,
      proofBound: cp.bestObjectiveBound() + kernel.forced.length, searchedStates: cp.numBranches}};
  } catch (error) { message = {error: serializeWorkerError(error)}; }
  finally {
    try { await api?.terminateLoadedRuntimeThreads(); }
    catch (error) { message = {error: {name: 'Error', message: 'CP-SAT cleanup failed: ' + (error?.message || String(error))}}; }
  }
  send(message);
}
const send = await attachWorkerEndpoint(run, {once: true});
