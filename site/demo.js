// Stands in for the Windows half, so the real screens work in a browser. Nothing is saved.
(() => {
  let demo, tell;
  const ready = fetch('demo.json').then((r) => r.json()).then((d) => { demo = d; });
  const answers = {
    overview: () => demo.overview,
    status: () => demo.overview.status,
    flight: ({ id }) => demo.details[id],
    granted: () => false,
    note: ({ text }) => {
      if (text.trim()) demo.overview.batches.unshift({ at: Date.now(), changes: [], notes: [{ at: Date.now(), text }], before: { minutes: 98, rate: 5.5 }, after: { minutes: 0, rate: 0 }, effect: 'too-soon' });
    },
    delete_note: ({ at }) => { for (const b of demo.overview.batches) b.notes = b.notes.filter((n) => n.at !== at); },
    ignore: ({ group, key }) => {
      demo.overview.ignored++;
      for (const b of demo.overview.batches) b.changes = b.changes.filter((c) => c.group !== group || c.key !== key);
    },
  };
  window.__TAURI__ = {
    core: {
      invoke: async (name, args) => {
        await ready;
        const answer = structuredClone(answers[name]?.(args));
        if (['note', 'delete_note', 'ignore'].includes(name)) {
          demo.overview.batches = demo.overview.batches.filter((b) => b.changes.length || b.notes.length);
          setTimeout(tell);
        }
        return answer;
      },
    },
    event: { listen: (_, f) => { tell = f; } },
  };
})();
