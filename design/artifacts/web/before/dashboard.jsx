import { useState } from 'react';

const days = ['Nov 26', 'Nov 27', 'Nov 28', 'Nov 29', 'Nov 30', 'Dec 1', 'Dec 2', 'Dec 3', 'Dec 4', 'Dec 5', 'Dec 6', 'Dec 7', 'Dec 8', 'Dec 9'];
const p50 = [118, 121, 115, 119, 124, 117, 112, 109, 111, 108, 104, 106, 101, 98];
const p95 = [412, 430, 398, 455, 470, 421, 389, 377, 391, 362, 348, 355, 333, 321];
const requests = [18.2, 19.1, 17.4, 16.8, 15.9, 21.3, 22.8, 23.1, 22.4, 24.0, 19.7, 18.9, 25.2, 26.1];

export default function Dashboard() {
  const [metric, setMetric] = useState('p95');
  const values = metric === 'p95' ? p95 : p50;
  const max = Math.max(...values);
  return (
    <div style={{ fontFamily: 'sans-serif', padding: 20 }}>
      <h1>📈 Hub Metrics Dashboard</h1>
      <p>Last 14 days of hub.herder.sh traffic</p>
      <div style={{ display: 'flex', gap: 20, marginBottom: 20 }}>
        <div style={{ border: '1px solid #ddd', padding: 15, borderRadius: 8 }}>
          <div>Requests / day</div>
          <div style={{ fontSize: 24, fontWeight: 'bold' }}>26.1k</div>
          <div style={{ color: 'green' }}>▲ 3.6%</div>
        </div>
        <div style={{ border: '1px solid #ddd', padding: 15, borderRadius: 8 }}>
          <div>p95 latency</div>
          <div style={{ fontSize: 24, fontWeight: 'bold' }}>321 ms</div>
          <div style={{ color: 'green' }}>▼ 3.6%</div>
        </div>
        <div style={{ border: '1px solid #ddd', padding: 15, borderRadius: 8 }}>
          <div>Error rate</div>
          <div style={{ fontSize: 24, fontWeight: 'bold' }}>0.12%</div>
          <div style={{ color: 'red' }}>▲ 0.02pp</div>
        </div>
        <div style={{ border: '1px solid #ddd', padding: 15, borderRadius: 8 }}>
          <div>Artifacts served</div>
          <div style={{ fontSize: 24, fontWeight: 'bold' }}>4,812</div>
          <div style={{ color: 'green' }}>▲ 12%</div>
        </div>
      </div>
      <div>
        <button onClick={() => setMetric('p50')}>p50</button>
        <button onClick={() => setMetric('p95')}>p95</button>
      </div>
      <h3>Latency ({metric}) in ms</h3>
      <div style={{ display: 'flex', alignItems: 'flex-end', height: 200, gap: 4 }}>
        {values.map((v, i) => (
          <div key={i} title={days[i] + ': ' + v + ' ms'} style={{ width: 30, height: (v / max) * 200, background: '#4a90d9' }} />
        ))}
      </div>
      <div style={{ display: 'flex', gap: 4 }}>
        {days.map(d => <div key={d} style={{ width: 30, fontSize: 9 }}>{d}</div>)}
      </div>
      <h3>Requests per day (thousands)</h3>
      <table border="1" cellPadding="5" style={{ borderCollapse: 'collapse' }}>
        <thead><tr><th>Day</th>{days.map(d => <th key={d}>{d}</th>)}</tr></thead>
        <tbody><tr><td>Requests</td>{requests.map((r, i) => <td key={i}>{r}</td>)}</tr></tbody>
      </table>
    </div>
  );
}
