import { useState } from 'react';

type Task = { id: number; title: string; done: boolean };

const initial: Task[] = [
  { id: 1, title: 'Draft the release notes', done: true },
  { id: 2, title: 'Record the onboarding demo', done: false },
  { id: 3, title: 'Review the pricing page copy', done: false },
  { id: 4, title: 'Ship 0.22 to TestFlight', done: false },
];

export default function Tasks() {
  const [tasks, setTasks] = useState<Task[]>(initial);
  const done = tasks.filter(task => task.done).length;
  const toggle = (id: number) =>
    setTasks(tasks.map(task => (task.id === id ? { ...task, done: !task.done } : task)));

  return (
    <main style={styles.page}>
      <style>{`
        body { margin: 0; background: #f6f7f9; color: #1d1d1f; font: 16px/1.5 system-ui, sans-serif; }
        @media (prefers-color-scheme: dark) { body { background: #161616; color: #ececec; } }
        label:hover { background: rgba(127, 127, 127, 0.08); }
      `}</style>
      <h1 style={styles.title}>This week</h1>
      <p style={styles.summary} aria-live="polite">
        {done} of {tasks.length} done
      </p>
      <progress value={done} max={tasks.length} style={styles.progress} />
      <ul style={styles.list}>
        {tasks.map(task => (
          <li key={task.id}>
            <label style={styles.row}>
              <input type="checkbox" checked={task.done} onChange={() => toggle(task.id)} />
              <span style={task.done ? styles.done : undefined}>{task.title}</span>
            </label>
          </li>
        ))}
      </ul>
    </main>
  );
}

const styles: Record<string, React.CSSProperties> = {
  page: { maxWidth: 480, margin: '0 auto', padding: '40px 20px' },
  title: { fontSize: 28, margin: '0 0 4px' },
  summary: { margin: '0 0 12px', opacity: 0.7 },
  progress: { width: '100%', height: 8, marginBottom: 20 },
  list: { listStyle: 'none', margin: 0, padding: 0 },
  row: { display: 'flex', gap: 12, alignItems: 'center', padding: '12px 8px', borderRadius: 8, cursor: 'pointer' },
  done: { textDecoration: 'line-through', opacity: 0.55 },
};
