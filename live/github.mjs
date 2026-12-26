// Puts Loomi's work on GitHub as it happens: every edit on the "building" branch, every finished change on "main".
// The token belongs to the person running this and stays on this server. The sandbox Loomi works in never gets it.
export function createGithub({ token, repo, fetchImpl = fetch, log = console.log }) {
  if (!/^[\w.-]+\/[\w.-]+$/.test(repo || "")) throw new Error("GITHUB_REPO should look like name/repo");
  async function api(method, path, body, okay = []) {
    const r = await fetchImpl(`https://api.github.com/repos/${repo}${path}`, { method, signal: AbortSignal.timeout(20000),
      headers: { authorization: `Bearer ${token}`, accept: "application/vnd.github+json", "x-github-api-version": "2022-11-28", "user-agent": "loomi" }, body: body ? JSON.stringify(body) : undefined });
    if (okay.includes(r.status)) return null;
    if (!r.ok) throw new Error(`${method} ${path.split("/").slice(0, 3).join("/")} answered ${r.status}`);
    return r.json();
  }
  const head = async (branch) => (await api("GET", `/git/ref/heads/${branch}`, null, [404]))?.object.sha;
  /** One commit holding `files` ({ path: text }) on top of the branch. Never forces, never deletes. */
  async function commit(branch, message, files) {
    const own = await head(branch), parent = own || (await head("main"));
    if (!parent) throw new Error("the repo has no main branch yet, so upload the project first");
    const base = (await api("GET", `/git/commits/${parent}`)).tree.sha;
    const tree = await api("POST", "/git/trees", { base_tree: base, tree: Object.entries(files).map(([path, content]) => ({ path, mode: "100644", type: "blob", content })) });
    if (tree.sha === base) return;
    const c = await api("POST", "/git/commits", { message, tree: tree.sha, parents: [parent] });
    if (own) await api("PATCH", `/git/refs/heads/${branch}`, { sha: c.sha }); else await api("POST", "/git/refs", { ref: `refs/heads/${branch}`, sha: c.sha });
  }
  // One at a time and in order. GitHub being down never stops Loomi: what failed goes along with the next push.
  let line = Promise.resolve(); const owed = {};
  function push(branch, message, files) {
    return (line = line.then(async () => {
      const mine = { ...owed[branch], ...files };
      try { await commit(branch, message, mine); owed[branch] = {}; return true; } catch (e) { owed[branch] = mine; log("github:", e.message); return false; }
    }));
  }
  return { push, url: `https://github.com/${repo}` };
}
