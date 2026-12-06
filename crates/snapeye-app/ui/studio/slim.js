// "Slim state and catalogs" (design/STUDIO-PROTOCOL.md): the page asks for the live part of the state
// and fetches the rarely changing catalogs only when their revision changes, then puts them back so the
// rest of the page reads the full shape (studio_core::catalog::expand is the reference).

/** Put the held catalogs back into a slim state. Returns a new state; the argument is not changed. */
export function expand(state, catalogs) {
  if (!state?.items) return state;
  const tiles = catalogs.layouts, titles = catalogs.titles, fixed = catalogs.static;
  const items = state.items.filter((i) => i.kind !== "catalog").map((i) => {
    let it = i;
    if (it.kind === "layout" && tiles?.[it.id] !== undefined) it = { ...it, tiles: tiles[it.id] };
    if (it.kind === "titles" && titles) it = { ...it, gallery: [...(titles.gallery ?? []), ...(it.gallery ?? [])] };
    for (const [key, value] of Object.entries(fixed ?? {})) {
      const dot = key.indexOf(".");
      if (dot > 0 && key.slice(0, dot) === it.kind) it = { ...it, [key.slice(dot + 1)]: value };
    }
    if (it.kind === "stream" && fixed?.stream_presets) it = { ...it, presets: fixed.stream_presets };
    return it;
  });
  items.push(...(titles?.items ?? []));
  if (fixed?.plugin_catalog) items.push(fixed.plugin_catalog);
  return { ...state, items };
}

/** A caller that asks for slim state and answers with the full shape. `call(req)` resolves to the
 *  state, `raw(req)` to the whole reply (catalogs are not states). */
export function slimCaller(call, raw) {
  const held = {}, revs = {};
  return async (req) => {
    const state = await call({ ...req, slim: true });
    const wanted = (state?.items ?? []).filter((i) => i.kind === "catalog" && revs[i.name] !== i.rev);
    await Promise.all(wanted.map(async ({ name }) => {
      const r = await raw({ op: "catalog", name });
      if (!r?.ok) throw new Error(r?.error || "That didn't work");
      held[name] = r.catalog; revs[name] = r.rev;
    }));
    return expand(state, held);
  };
}
