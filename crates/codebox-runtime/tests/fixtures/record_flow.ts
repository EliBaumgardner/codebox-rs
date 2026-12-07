// Records TreeJev's own flow behaviour as fixtures for the Rust port: function-level cases and whole hook
// sessions run through runLane in a synthetic project. Run from the TreeJev checkout:
//   npx tsx <this file> <out dir> [<private project root>]
import fs from 'fs';
import os from 'os';
import path from 'path';

const SRC = path.join(process.cwd(), 'src');
const out = path.resolve(process.argv[2]);
const privateProject = process.argv[3] ? path.resolve(process.argv[3]) : null;

async function main() {
  const conditions = await import(path.join(SRC, 'flow/conditions'));
  const hookOutput = await import(path.join(SRC, 'flow/hook-output'));
  const commands = await import(path.join(SRC, 'flow/commands'));
  const repair = await import(path.join(SRC, 'flow/repair'));
  const plugins = await import(path.join(SRC, 'flow/plugins'));
  const turnRecord = await import(path.join(SRC, 'flow/turn-record'));
  const treeRepo = await import(path.join(SRC, 'server/tree-repository'));
  const defaultFlow = await import(path.join(SRC, 'flow/default-flow'));
  const invariants = await import(path.join(SRC, 'models/flow-invariants'));
  const instructions = await import(path.join(SRC, 'flow/instructions'));
  const lane = await import(path.join(SRC, 'flow/lane-runner'));

  const work = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'flowfx-')));
  const fx: Record<string, any> = {};

  // conditions
  const turn = { steps: { turn: { action: 'code', confidence: 0.4 } }, values: { x: 1, flag: true, name: 'a b' } };
  const payload = { prompt: 'fix -deep it', tool_name: 'Edit', tool_input: { file_path: '/p/Source/a.cpp', n: null } };
  const scope = { turn, payload };
  fx.readPath = ['turn.steps.turn.action', 'turn.values.x', 'turn.values.missing', 'payload.prompt', 'payload.tool_input.file_path',
    'payload.tool_input.n', 'payload.tool_input.file_path.length', 'other.x', 'turn', 'payload.tool_name']
    .map((p) => ({ path: p, value: conditions.readPath(p, scope) === undefined ? { undefined: true } : conditions.readPath(p, scope) }));
  const whens: any[] = [
    undefined, {}, { all: [] }, { any: [] },
    { all: [{ path: 'turn.steps.turn.action', equals: 'code' }] },
    { all: [{ path: 'turn.steps.turn.action', equals: 'light' }] },
    { all: [{ path: 'turn.values.x', equals: 1 }] },
    { all: [{ path: 'turn.values.x', equals: 1.0 }] },
    { all: [{ path: 'turn.values.x', equals: '1' }] },
    { all: [{ path: 'turn.values.flag', equals: true }] },
    { all: [{ path: 'turn.steps.turn.action', in: ['light', 'code'] }] },
    { all: [{ path: 'turn.values.x', in: [2, 1] }] },
    { all: [{ path: 'payload.prompt', matches: '-[Dd][Ee][Ee][Pp]([^A-Za-z0-9_-]|$)' }] },
    { all: [{ path: 'payload.prompt', matches: '^(?!\\s*Waiting:)' }] },
    { all: [{ path: 'turn.values.x', matches: '1' }] },
    { all: [{ path: 'payload.tool_input.n', exists: true }] },
    { all: [{ path: 'payload.tool_input.n', exists: false }] },
    { all: [{ path: 'payload.missing', exists: false }] },
    { all: [{ path: 'payload.prompt', exists: true }] },
    { all: [{ path: 'payload.prompt' }] },
    { any: [{ path: 'turn.values.x', equals: 2 }, { path: 'turn.values.flag', equals: true }] },
    { any: [{ path: 'turn.values.x', equals: 2 }, { path: 'turn.values.flag', equals: false }] },
    { all: [{ path: 'turn.values.x', equals: 1 }], any: [{ path: 'turn.values.x', equals: 2 }] },
    { all: [{ path: 'turn.values.name', matches: '\\bb$' }] },
  ];
  fx.whenHolds = whens.map((when) => ({ when: when === undefined ? null : when, holds: conditions.whenHolds(when, scope) }));
  fx.matcherAccepts = [
    [undefined, 'Edit'], [undefined, undefined], ['Edit|Write', 'Edit'], ['Edit|Write', 'Editor'], ['Edit|Write', undefined],
    ['Bash', 'run_command'], ['Edit', 'replace_file_content'], ['Write', 'write_to_file'], ['MultiEdit', 'replace_file_content'],
    ['run_command', 'Bash'], ['mcp__.*', 'mcp__treejev__x'], ['Agent|Task', 'Task'], ['Edit', 7],
  ].map(([m, t]) => ({ matcher: m ?? null, tool: t === undefined ? { undefined: true } : t, accepts: conditions.matcherAccepts(m, t) }));

  // hook output
  const stdouts = [
    '', '   ', 'plain text\n', '{"context":"c1","block":"b1","report":"r1","set":{"a":1,"b":"x"}}',
    '{"hookSpecificOutput":{"additionalContext":"ctx","permissionDecision":"deny","permissionDecisionReason":"why"}}',
    '{"hookSpecificOutput":{"permissionDecision":"deny"}}', '{"decision":"block","reason":"stop it"}', '{"decision":"block"}',
    '{"systemMessage":"note","suppressOutput":true}', '{"systemMessage":"note2"}', '{"continue":false,"stopReason":"halt"}',
    '{"continue":false}', '{not json', '{"set":null,"context":5}', '[1,2]',
  ];
  fx.mergeCommandOutput = stdouts.map((stdout) => {
    const outcome = hookOutput.emptyOutcome();
    hookOutput.mergeCommandOutput(outcome, stdout);
    return { stdout, outcome };
  });
  const outcomes = [
    hookOutput.emptyOutcome(),
    { context: ['a', ' ', 'b'], blocks: [], reports: [], values: {}, suppressedReports: 0 },
    { context: ['a'], blocks: ['no', 'never'], reports: ['r'], values: {}, suppressedReports: 0 },
    { context: [], blocks: ['no'], reports: ['r1', 'r2'], values: {}, suppressedReports: 2 },
    { context: ['c'], blocks: [], reports: ['r1'], values: {}, suppressedReports: 1, stopReason: 'halt' },
    { context: [], blocks: ['  '], reports: [], values: {}, suppressedReports: 0 },
  ];
  fx.toHookOutput = [];
  for (const event of ['SessionStart', 'UserPromptSubmit', 'PreToolUse', 'PostToolUse', 'Stop', 'PreInvocation']) {
    outcomes.forEach((outcome, index) => {
      for (const active of [false, true]) {
        const entry: any = { event, outcome: index, active, agy: hookOutput.toAntigravityHookOutput(event, outcome, active) };
        if (event !== 'PreInvocation') {
          entry.claude = hookOutput.toHookOutput(event, outcome, active);
        }
        fx.toHookOutput.push(entry);
      }
    });
  }
  fx.outcomes = outcomes;
  fx.tailLines = [['a\nb\nc\n', 2], ['a\nb\nc', 5], ['', 3], ['x\n\n\n', 1], ['a\r\nb\n  ', 1]].map(([t, n]) => ({ text: t, count: n, tail: commands.tailLines(t, n) }));

  // repair
  fx.repair = [];
  for (const event of ['SessionStart', 'UserPromptSubmit', 'PreToolUse', 'PostToolUse', 'Stop']) {
    for (const agent of ['claude', 'agy']) {
      fx.repair.push({ event, agent, output: repair.repairOutput(event, 'tree "x" does not load (in Stop)', agent) });
    }
  }
  fx.repairNotice = { claude: repair.repairNotice('r', 'claude'), agy: repair.repairNotice('r', 'agy'), directive: repair.repairDirective('r') };

  // plugins, ids, keys
  fx.pluginEnvName = ['codebox', 'research-suite', 'a.b@c', 'Ünï'].map((n) => [n, plugins.pluginEnvName(n)]);
  const registry = path.join(work, 'installed_plugins.json');
  const install = (p: string) => { fs.mkdirSync(p, { recursive: true }); return p; };
  fs.writeFileSync(registry, JSON.stringify({ version: 2, plugins: {
    'codebox@codebox': [{ scope: 'user', installPath: install(path.join(work, 'cache/codebox/user')) },
      { scope: 'project', projectPath: path.join(work, 'proj'), installPath: install(path.join(work, 'cache/codebox/project')) }],
    'gone@x': [{ scope: 'user', installPath: path.join(work, 'missing') }],
    'only@x': [{ scope: 'project', projectPath: '/elsewhere', installPath: install(path.join(work, 'cache/only')) }],
  } }));
  process.env.TREEJEV_CLAUDE_PLUGINS_FILE = registry;
  fx.resolvePlugin = [['codebox', path.join(work, 'proj')], ['codebox', path.join(work, 'other')], ['gone', work], ['only', work], ['none', work]]
    .map(([name, dir]) => ({ name, project: path.relative(work, dir), path: plugins.resolvePluginPath(name, dir) && path.relative(work, plugins.resolvePluginPath(name, dir)) }));
  fx.sanitizeTreeId = ['rules_need', ' Rules Need.json ', 'a/b\\c', '__x__', 'ÄB-c_d', 'x.JSON'].map((id) => [id, treeRepo.sanitizeTreeId(id)]);
  fx.projectKey = ['/tmp/a', '/Users/x/My Project', '/tmp/a/', '/'].map((p) => [p, turnRecord.projectKey(p)]);
  fx.defaultFlow = [[{}, null], [{ activeTree: 'turn_test', reportTreesOnStop: true }, null], [{ activeTree: 'turn_test' }, 'other'], [{ activeTree: '' }, null]]
    .map(([config, explicit]) => ({ config, explicit, flow: defaultFlow.defaultFlowFor(config, explicit || undefined) }));

  // projectRootFor on folder layouts
  const layouts: Record<string, string[]> = {
    tooling: ['tooling/treejev/config.json', 'tooling/treejev/trees/a.json', 'src/deep/x.txt'],
    plain: ['treejev/config.json', 'treejev/trees/a.json', 'src/x.txt'],
    hidden: ['.treejev/config.json', 'sub/y.txt'],
    treesOnly: ['treejev/trees/a.json', 'sub/inner/z.txt'],
    nested: ['tooling/treejev/config.json', 'bed/treejev/trees/a.json', 'bed/q.txt'],
    none: ['a/b/c.txt'],
  };
  fx.projectRootFor = [];
  for (const [name, files] of Object.entries(layouts)) {
    const base = path.join(work, 'layouts', name);
    for (const f of files) { fs.mkdirSync(path.dirname(path.join(base, f)), { recursive: true }); fs.writeFileSync(path.join(base, f), '{}'); }
    for (const f of files) {
      const start = path.dirname(path.join(base, f));
      fx.projectRootFor.push({ layout: name, start: path.relative(base, start), root: path.relative(base, lane.projectRootFor(start)) });
    }
  }

  // report parsing
  const toolText = '[TreeJev: helper_test | Final Action: helped]\nDirective: d\nEffects: {"report":"from tool","set":{"k":"v"},"checks":["lint"]}\n[TreeJev: other | Error: boom]\nEffects: {bad json\n[TreeJev: t2 | Final Action: x]';
  fx.parseTreeRuns = [toolText, '', 'no runs', '[TreeJev: a|b] [TreeJev: c | d]'].map((t) => ({ text: t, runs: lane.parseTreeRuns(t) }));
  fx.parseReportEffects = [toolText, 'Effects: {"a":1}', '[TreeJev: z | y]\nEffects: {"block":"b"}\nEffects: {"report":"r"}'].map((t) => ({ text: t, effects: lane.parseReportEffects(t) }));
  const agyRaw = [
    [{ toolCall: { name: 'run_command', args: { CommandLine: 'ls', Cwd: '/w' } }, conversationId: 'c1', workspacePaths: ['/w'] }, undefined],
    [{ toolCall: { name: 'write_to_file', args: { TargetFile: '/w/a.cpp' } }, error: 'x', conversationId: 'c1' }, undefined],
    [{ invocationNum: 1, prompt: 'hi', conversationId: 'c2', workspacePaths: ['/w'] }, undefined],
    [{ executionNum: 3, session_id: 's', cwd: '/w' }, undefined],
    [{ workspacePaths: ['/w'], conversationId: 'c3' }, undefined],
    [{ prompt: 'p', stop_hook_active: true }, 'Stop'],
    [{}, undefined],
  ];
  fx.normalizeAntigravity = agyRaw.map(([raw, ev]) => ({ raw, event: ev ?? null, payload: lane.normalizeAntigravityPayload(raw, ev) }));

  // the synthetic project
  const trees = makeTrees();
  const flow = makeFlow();
  fx.trees = trees;
  fx.flow = flow;
  const project = path.join(work, 'project');
  writeProject(project, trees, { test_flow: flow }, { activeFlow: 'test_flow' });
  process.env.TREEJEV_GLOBAL_DIR = path.join(work, 'global');
  process.env.TMPDIR = path.join(work, 'tmp');
  fs.mkdirSync(process.env.TMPDIR, { recursive: true });
  delete process.env.TREEJEV_PROJECT_DIR; delete process.env.TREEJEV_TREES_DIR; delete process.env.TREEJEV_FLOWS_DIR;
  process.chdir(project);
  const loadGraph = (id: string) => { try { return treeRepo.loadTree(id).graph; } catch { return null; } };
  const lookup = { loadTree: (id: string) => { try { return { graph: treeRepo.loadTree(id).graph }; } catch (e: any) { return { error: e.message }; } }, resolvePlugin: (n: string) => plugins.resolvePluginPath(n, project) };
  fx.validate = brokenFlows(flow).map(({ name, flow: f }) => ({ name, flow: f, report: invariants.validateFlow(f, lookup) }));
  fx.instructions = { protocol: instructions.renderFlowInstructions(flow, loadGraph), cursor: instructions.renderCursorRule(flow),
    agentTrees: instructions.agentTreesOf(flow, loadGraph), protocolFile: instructions.agentProtocolFileFor(project) };
  fx.hookRunTrees = Array.from(lane.hookRunTrees(flow, loadGraph)).sort();
  const runner = await import(path.join(SRC, 'mcp/runner'));
  fx.reportWithEffects = [];
  for (const [treeId, state] of [['turn_test', { prompt: 'fix it' }], ['after_test', { prompt: 'p' }], ['gate_test', { tool_name: 'Write' }]] as const) {
    const result = await runner.runTreeToCompletion(loadGraph(treeId), treeId, state, { useMock: true });
    fx.reportWithEffects.push({ treeId, state, plain: runner.formatEvaluationReport(result), withEffects: runner.formatEvaluationReport(result, true) });
  }

  fx.sessions = [];
  const sessions = makeSessions();
  for (const session of sessions) {
    const dir = path.join(work, 'projects', session.name);
    const sessionFlow = session.flow === 'missing' ? { ...flow, lanes: { ...flow.lanes, UserPromptSubmit: { steps: [{ id: 'turn', label: 'Turn', kind: 'tree', treeId: 'no_such_tree' }] } } } : flow;
    const config = session.flow === 'default' ? { activeTree: 'gate_test', reportTreesOnStop: true } : session.flow === 'defaultOwing' ? { activeTree: 'turn_test' } : { activeFlow: 'test_flow' };
    writeProject(dir, trees, { test_flow: sessionFlow }, config);
    const record: any = { name: session.name, agent: session.agent, events: [] };
    for (const raw of session.events) {
      const text = JSON.stringify(raw).split('<project>').join(dir);
      let payload = JSON.parse(text);
      if (session.agent === 'agy') {
        payload = lane.normalizeAntigravityPayload(payload, raw.__event);
      }
      const result = await lane.runLane(payload, { agent: session.agent, evaluation: { useMock: true }, resuming: raw.__resuming === true });
      process.chdir(project);
      const sessionId = payload.session_id || 'unknown';
      const turnFile = turnRecord.turnRecordPath(dir, sessionId);
      const decisionFile = lane.turnDecisionPath(sessionId);
      const repairFolder = repair.repairDir(sessionId);
      const readFolder = (folder: string) => fs.existsSync(folder) ? Object.fromEntries(fs.readdirSync(folder).sort().map((f) => [f, fs.readFileSync(path.join(folder, f), 'utf-8')])) : null;
      record.events.push({
        payload: raw,
        output: result.output,
        failed: result.failed,
        turn: fs.existsSync(turnFile) ? JSON.parse(fs.readFileSync(turnFile, 'utf-8')) : null,
        history: turnRecord.readTurnHistory(dir, sessionId).map((t: any) => t.turn),
        decision: fs.existsSync(decisionFile) ? JSON.parse(fs.readFileSync(decisionFile, 'utf-8')) : null,
        repair: readFolder(repairFolder),
      });
    }
    record.project = dir;
    fx.sessions.push(record);
  }
  fx.work = work;

  fs.mkdirSync(out, { recursive: true });
  fs.writeFileSync(path.join(out, 'expected.json'), JSON.stringify(scrub(fx, work), null, 1));

  if (privateProject) {
    const priv: any = {};
    const paths = path.join(out, 'private');
    process.chdir(privateProject);
    const realFlowId = JSON.parse(fs.readFileSync(path.join(treeRepo.projectTreeJevDir(privateProject), 'config.json'), 'utf-8')).activeFlow;
    const realFlow = JSON.parse(fs.readFileSync(path.join(treeRepo.projectTreeJevDir(privateProject), 'flows', `${realFlowId}.json`), 'utf-8'));
    const realLookup = { loadTree: lookup.loadTree, resolvePlugin: (n: string) => plugins.resolvePluginPath(n, privateProject) };
    delete process.env.TREEJEV_CLAUDE_PLUGINS_FILE;
    priv.flowId = realFlowId;
    priv.project = privateProject;
    priv.validate = invariants.validateFlow(realFlow, realLookup);
    priv.protocol = instructions.renderFlowInstructions(realFlow, loadGraph);
    priv.hookRunTrees = Array.from(lane.hookRunTrees(realFlow, loadGraph)).sort();
    priv.agentTrees = instructions.agentTreesOf(realFlow, loadGraph);
    fs.mkdirSync(paths, { recursive: true });
    fs.writeFileSync(path.join(paths, 'expected.json'), JSON.stringify(priv, null, 1));
    fs.writeFileSync(path.join(paths, 'flow.json'), JSON.stringify(realFlow, null, 1));
  }
}

function scrub(value: any, work: string): any {
  return JSON.parse(JSON.stringify(value).split(work).join('<work>'));
}

function writeProject(dir: string, trees: Record<string, any>, flows: Record<string, any>, config: Record<string, any>) {
  fs.rmSync(dir, { recursive: true, force: true });
  const base = path.join(dir, 'tooling', 'treejev');
  fs.mkdirSync(path.join(base, 'trees'), { recursive: true });
  fs.mkdirSync(path.join(base, 'flows'), { recursive: true });
  for (const [id, tree] of Object.entries(trees)) fs.writeFileSync(path.join(base, 'trees', `${id}.json`), JSON.stringify(tree, null, 2));
  for (const [id, flow] of Object.entries(flows)) fs.writeFileSync(path.join(base, 'flows', `${id}.json`), JSON.stringify(flow, null, 2));
  fs.writeFileSync(path.join(base, 'config.json'), JSON.stringify(config));
  fs.writeFileSync(path.join(dir, '.treejev.json'), JSON.stringify({ evaluationMode: 'mock' }));
}

const at = { x: 0, y: 0 };

function makeTrees(): Record<string, any> {
  return {
    turn_test: {
      id: 'turn_test', name: 'Turn test', rootId: 'isFix', edges: {}, globalState: {},
      nodes: {
        isFix: { id: 'isFix', label: 'isFix', position: at, config: { kind: 'noul', statement: 'The prompt asks for a fix', threshold: 0.5, match: { field: 'prompt', prefix: 'fix' }, trueChildId: 'code', falseChildId: 'question' } },
        code: { id: 'code', label: 'code', parentId: 'isFix', position: at, config: { kind: 'action', description: 'Write the change', directive: 'Fix {{prompt}} and test it.', checks: ['lint', 'stopcheck'], effects: { trees: ['after_test'], set: { mode: 'code', tested: false } } } },
        question: { id: 'question', label: 'question', parentId: 'isFix', position: at, config: { kind: 'noul', statement: 'The prompt asks a question about how something works', threshold: 0.5, trueChildId: 'light', falseChildId: 'kind' } },
        light: { id: 'light', label: 'light', parentId: 'question', position: at, config: { kind: 'action', description: 'Answer', directive: 'Answer {{prompt}} briefly.', effects: { report: 'light turn for {{prompt}}' } } },
        kind: { id: 'kind', label: 'kind', parentId: 'question', position: at, config: { kind: 'choice', instructions: 'Which kind of work', field: 'kind', options: [{ id: 'research', label: 'research', childId: 'research' }, { id: 'deep', label: 'deep work', childId: 'deep' }] } },
        research: { id: 'research', label: 'research', parentId: 'kind', position: at, config: { kind: 'action', description: 'Look it up', context: 'ctx for {{prompt}}', effects: { delegate: [{ treeId: 'helper_test', instruction: 'before you answer' }] } } },
        deep: { id: 'deep', label: 'deep', parentId: 'kind', position: at, config: { kind: 'action', description: 'Plan first', directive: 'Plan {{prompt}}.', checks: ['stopcheck'], effects: { block: 'deep turns plan first' } } },
      },
    },
    after_test: {
      id: 'after_test', name: 'After', rootId: 'done', edges: {}, globalState: {},
      nodes: { done: { id: 'done', label: 'afterDone', position: at, config: { kind: 'action', description: 'After', directive: 'Report {{prompt}}.', effects: { block: 'after says stop: {{prompt}}' } } } },
    },
    helper_test: {
      id: 'helper_test', name: 'Helper', rootId: 'h', edges: {}, globalState: {},
      nodes: { h: { id: 'h', label: 'helped', position: at, config: { kind: 'action', description: 'Helped', effects: { report: 'helper ran' } } } },
    },
    gate_test: {
      id: 'gate_test', name: 'Gate', rootId: 'isWrite', edges: {}, globalState: {},
      nodes: {
        isWrite: { id: 'isWrite', label: 'isWrite', position: at, config: { kind: 'noul', statement: 'The tool writes', threshold: 0.5, match: { field: 'tool_name', prefix: 'Write' }, trueChildId: 'deny', falseChildId: 'allow' } },
        deny: { id: 'deny', label: 'deny', parentId: 'isWrite', position: at, config: { kind: 'action', description: 'Deny', effects: { block: 'no writes with {{tool_name}}' } } },
        allow: { id: 'allow', label: 'allow', parentId: 'isWrite', position: at, config: { kind: 'action', description: 'Allow', directive: 'Go ahead.' } },
      },
    },
  };
}

function makeFlow(): any {
  return {
    id: 'test_flow', name: 'Test flow', reportTrees: true, injectInstructions: true,
    checks: {
      lint: { event: 'PostToolUse', matcher: 'Edit|Write', command: 'printf \'{"context":"lint ran on %s"}\' "$ROUTE_CHECK_FILE"' },
      stopcheck: { event: 'Stop', command: 'echo "stop check output"; exit 1' },
    },
    lanes: {
      SessionStart: { steps: [{ id: 'hello', label: 'Hello', kind: 'command', command: 'echo "session context for $TREEJEV_EVENT"' }] },
      UserPromptSubmit: { steps: [
        { id: 'turn', label: 'Turn', kind: 'tree', treeId: 'turn_test', input: { from: 'payload' },
          overrides: [{ when: { all: [{ path: 'payload.prompt', matches: '-[Dd][Ee][Ee][Pp]([^A-Za-z0-9_-]|$)' }] }, action: 'deep', reason: '-deep in the prompt' }],
          confidenceFloor: { floor: 0.99, appliesTo: ['light'], action: 'code' } },
        { id: 'after-turn', label: 'After turn', kind: 'command', when: { all: [{ path: 'turn.steps.turn.action', equals: 'code' }] }, command: 'echo \'{"set":{"x":1},"report":"coded"}\'' },
        { id: 'ask-helper', label: 'Ask helper', kind: 'agentTree', treeId: 'helper_test', instruction: 'if unsure', when: { any: [{ path: 'payload.prompt', matches: 'help' }] } },
        { id: 'env', label: 'Env', kind: 'command', command: 'echo "step=$TREEJEV_STEP blocks=$TREEJEV_BLOCKS event=$TREEJEV_EVENT"; cat > /dev/null' },
      ] },
      PreToolUse: { steps: [
        { id: 'gate', label: 'Gate', kind: 'tree', treeId: 'gate_test', matcher: 'Edit|Write' },
        { id: 'deny-source', label: 'Deny Source', kind: 'command', matcher: 'Edit|Write', command: 'if grep -q "Source/"; then echo "no Source edits" >&2; exit 2; fi' },
      ] },
      PostToolUse: { steps: [{ id: 'post-checks', label: 'Post checks', kind: 'owedChecks', matcher: 'Edit|Write' }] },
      Stop: { steps: [
        { id: 'soft-fail', label: 'Soft fail', kind: 'command', command: 'echo soft >&2; exit 1' },
        { id: 'hard-fail', label: 'Hard fail', kind: 'command', required: true, when: { all: [{ path: 'turn.values.x', equals: 1 }] }, command: 'echo hard >&2; exit 3' },
        { id: 'after', label: 'After', kind: 'tree', treeId: 'after_test', owed: true },
        { id: 'stop-checks', label: 'Stop checks', kind: 'owedChecks' },
        { id: 'report', label: 'Report', kind: 'treeReport' },
      ] },
    },
  };
}

function brokenFlows(flow: any): { name: string; flow: any }[] {
  const clone = () => JSON.parse(JSON.stringify(flow));
  const cases: { name: string; flow: any }[] = [{ name: 'valid', flow }];
  const add = (name: string, change: (f: any) => void) => { const f = clone(); change(f); cases.push({ name, flow: f }); };
  add('noName', (f) => { f.name = ''; });
  add('badLane', (f) => { f.lanes.Whenever = { steps: [] }; });
  add('plugin', (f) => { f.plugins = ['codebox', 'nope']; });
  add('checks', (f) => { f.checks.bad = { event: 'Later', command: '' }; f.checks.matched = { event: 'Stop', matcher: 'Edit', command: 'x' }; f.checks.regex = { event: 'PreToolUse', matcher: '(', command: 'x' }; });
  add('steps', (f) => {
    f.lanes.UserPromptSubmit.steps.push({ id: 'turn', label: 'dup', kind: 'command', command: 'x' });
    f.lanes.UserPromptSubmit.steps.push({ id: 'k', label: 'k', kind: 'mystery' });
    f.lanes.UserPromptSubmit.steps.push({ id: 'm', label: 'm', kind: 'command', command: 'x', matcher: 'Edit' });
    f.lanes.PreToolUse.steps.push({ id: 'r', label: 'r', kind: 'command', command: 'x', matcher: '[' });
    f.lanes.UserPromptSubmit.steps.push({ id: 'w', label: 'w', kind: 'command', command: 'x', when: { all: [{ path: 'state.x', equals: 1 }, { path: 'payload.p', matches: '(' }, { path: 'turn.steps.later.action', equals: 'a' }] } });
    f.lanes.UserPromptSubmit.steps.push({ id: 'tr', label: 'tr', kind: 'treeReport' });
    f.lanes.UserPromptSubmit.steps.push({ id: 'nc', label: 'nc', kind: 'command' });
    f.lanes.UserPromptSubmit.steps.push({ id: 'ni', label: 'ni', kind: 'agentTree', treeId: 'helper_test' });
    f.lanes.UserPromptSubmit.steps.push({ id: 'in', label: 'in', kind: 'tree', treeId: 'helper_test', input: { from: 'command' } });
    f.lanes.UserPromptSubmit.steps.push({ id: 'ow', label: 'ow', kind: 'command', command: 'x', owed: true });
    f.lanes.UserPromptSubmit.steps.push({ id: 'nt', label: 'nt', kind: 'tree' });
    f.lanes.UserPromptSubmit.steps.push({ id: 'missing', label: 'missing', kind: 'tree', treeId: 'no_such_tree' });
    f.lanes.Stop.steps.push({ id: 'later', label: 'later', kind: 'command', command: 'x' });
    f.lanes.UserPromptSubmit.steps.push({ label: 'noid', kind: 'command', command: 'x' });
  });
  add('overrides', (f) => { const t = f.lanes.UserPromptSubmit.steps[0]; t.overrides.push({ when: {}, action: 'nothing' }); t.confidenceFloor.action = 'nowhere'; });
  add('owed', (f) => { f.lanes.Stop.steps = f.lanes.Stop.steps.filter((s: any) => s.id !== 'after' && s.id !== 'stop-checks'); f.lanes.Stop.steps.push({ id: 'extra', label: 'extra', kind: 'tree', treeId: 'helper_test', owed: true }); });
  add('noRegistry', (f) => { delete f.checks; f.lanes.Stop.steps = f.lanes.Stop.steps.filter((s: any) => s.id !== 'stop-checks'); });
  add('sessionBlock', (f) => { f.lanes.SessionStart.steps.push({ id: 'ss', label: 'ss', kind: 'tree', treeId: 'after_test' }); });
  add('stopDirective', (f) => { f.lanes.Stop.steps.push({ id: 'sg', label: 'sg', kind: 'tree', treeId: 'gate_test' }); f.lanes.PreToolUse.steps = f.lanes.PreToolUse.steps.filter((s: any) => s.id !== 'gate'); });
  add('noLanes', (f) => { delete f.lanes; });
  return cases;
}

function makeSessions(): any[] {
  const base = (event: string, extra: any = {}) => ({ session_id: 'sess-1', hook_event_name: event, cwd: '<project>', ...extra });
  const s2 = (event: string, extra: any = {}) => ({ ...base(event, extra), session_id: 'sess-2' });
  return [
    { name: 'claude', agent: 'claude', flow: 'test', events: [
      base('SessionStart'),
      base('UserPromptSubmit', { prompt: 'fix the bug' }),
      base('PreToolUse', { tool_name: 'Write', tool_input: { file_path: '<project>/Source/a.cpp', content: 'x' } }),
      base('PreToolUse', { tool_name: 'Edit', tool_input: { file_path: '<project>/docs/x.md' } }),
      base('PreToolUse', { tool_name: 'Bash', tool_input: { command: 'ls' } }),
      base('PostToolUse', { tool_name: 'Edit', tool_input: { file_path: '<project>/docs/x.md' }, tool_response: 'ok' }),
      base('PostToolUse', { tool_name: 'mcp__treejev__treejev_run_helper_test', tool_input: { state: { prompt: 'p' } }, tool_response: [{ type: 'text', text: '[TreeJev: helper_test | Final Action: helped]\nEffects: {"report":"helper ran","set":{"k":"v"},"checks":[]}' }] }),
      base('PostToolUse', { tool_name: 'mcp__treejev__treejev_evaluate', tool_response: { content: '[TreeJev: turn_test | Final Action: code]\nEffects: {"block":"ignored"}' } }),
      base('Stop', { stop_hook_active: false }),
      base('Stop', { stop_hook_active: true }),
      base('UserPromptSubmit', { prompt: 'what does it do -deep' }),
      base('Stop', { stop_hook_active: false }),
      base('UserPromptSubmit', { prompt: '<task-notification> done' }),
      base('UserPromptSubmit', { prompt: 'how does the thing work, help' }),
      base('PostToolUse', { tool_name: 'mcp__treejev__treejev_run_helper_test', tool_response: '[TreeJev: helper_test | Final Action: helped]' }),
      base('Stop'),
    ] },
    { name: 'missed', agent: 'claude', flow: 'test', events: [
      s2('UserPromptSubmit', { prompt: 'zzz' }),
      s2('Stop'),
      s2('UserPromptSubmit', { prompt: 'zzz research', kind: 'research' }),
    ] },
    { name: 'repair', agent: 'claude', flow: 'missing', events: [
      { ...base('UserPromptSubmit', { prompt: 'fix it' }), session_id: 'sess-3' },
      { ...base('PreToolUse', { tool_name: 'Bash', tool_input: { command: 'ls' } }), session_id: 'sess-3' },
      { ...base('UserPromptSubmit', { prompt: 'again' }), session_id: 'sess-3', __resuming: true },
      { ...base('Stop', { stop_hook_active: true }), session_id: 'sess-3' },
    ] },
    { name: 'default', agent: 'claude', flow: 'default', events: [
      { ...base('SessionStart'), session_id: 'sess-4' },
      { ...base('UserPromptSubmit', { prompt: 'fix x' }), session_id: 'sess-4' },
      { ...base('Stop'), session_id: 'sess-4' },
    ] },
    { name: 'floor', agent: 'claude', flow: 'test', events: [
      { ...base('UserPromptSubmit', { prompt: 'a question about how something works' }), session_id: 'sess-6' },
      { ...base('UserPromptSubmit', { prompt: 'the prompt asks a question about how something works' }), session_id: 'sess-6' },
    ] },
    { name: 'defaultOwing', agent: 'claude', flow: 'defaultOwing', events: [
      { ...base('UserPromptSubmit', { prompt: 'fix x' }), session_id: 'sess-5' },
    ] },
    { name: 'agy', agent: 'agy', flow: 'test', events: [
      { invocationNum: 1, prompt: 'fix the bug', conversationId: 'conv-1', workspacePaths: ['<project>'] },
      { toolCall: { name: 'write_to_file', args: { TargetFile: '<project>/Source/a.cpp' } }, conversationId: 'conv-1', workspacePaths: ['<project>'] },
      { toolCall: { name: 'run_command', args: { CommandLine: 'ls' } }, conversationId: 'conv-1', workspacePaths: ['<project>'] },
      { executionNum: 2, conversationId: 'conv-1', workspacePaths: ['<project>'] },
      { workspacePaths: ['<project>'], conversationId: 'conv-1' },
    ] },
  ];
}

main().catch((err) => { console.error(err); process.exit(1); });
