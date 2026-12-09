import { useState } from "react";
import { Area, AreaChart, Bar, BarChart, CartesianGrid, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { Activity, AlertTriangle, ArrowDownRight, ArrowUpRight, FileText, Gauge } from "lucide-react";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";

const days = ["Nov 26", "Nov 27", "Nov 28", "Nov 29", "Nov 30", "Dec 1", "Dec 2", "Dec 3", "Dec 4", "Dec 5", "Dec 6", "Dec 7", "Dec 8", "Dec 9"];
const p50 = [118, 121, 115, 119, 124, 117, 112, 109, 111, 108, 104, 106, 101, 98];
const p95 = [412, 430, 398, 455, 470, 421, 389, 377, 391, 362, 348, 355, 333, 321];
const requests = [18.2, 19.1, 17.4, 16.8, 15.9, 21.3, 22.8, 23.1, 22.4, 24.0, 19.7, 18.9, 25.2, 26.1];
const data = days.map((day, i) => ({ day, p50: p50[i], p95: p95[i], requests: requests[i] }));

type Stat = { label: string; value: string; change: string; good: boolean; up: boolean; icon: typeof Activity };
const stats: Stat[] = [
  { label: "Requests / day", value: "26.1k", change: "+3.6%", good: true, up: true, icon: Activity },
  { label: "p95 latency", value: "321 ms", change: "−3.6%", good: true, up: false, icon: Gauge },
  { label: "Error rate", value: "0.12%", change: "+0.02 pp", good: false, up: true, icon: AlertTriangle },
  { label: "Artifacts served", value: "4,812", change: "+12%", good: true, up: true, icon: FileText },
];

function ChartTooltip({ active, payload, label, unit }: any) {
  if (!active || !payload?.length) return null;
  return (
    <div className="rounded-lg border bg-popover px-3 py-2 text-xs shadow-md">
      <div className="font-medium">{label}</div>
      {payload.map((p: any) => (
        <div key={p.dataKey} className="mt-1 flex items-center gap-2 text-muted-foreground">
          <span className="size-2 rounded-full" style={{ background: p.color }} />
          {p.name}
          <span className="ml-auto pl-4 font-medium tabular-nums text-foreground">{p.value} {unit}</span>
        </div>
      ))}
    </div>
  );
}

const axis = { stroke: "var(--muted-foreground)", fontSize: 12, tickLine: false, axisLine: false };

export default function Dashboard() {
  const [percentile, setPercentile] = useState("p95");
  const [range, setRange] = useState("14");
  const shown = data.slice(-Number(range));

  return (
    <main className="min-h-screen bg-muted/40 dark:bg-background">
      <div className="mx-auto max-w-5xl px-4 py-8 sm:px-6 sm:py-12">
        <header className="flex flex-col gap-4 sm:flex-row sm:items-end sm:justify-between">
          <div>
            <div className="flex items-center gap-2 text-sm text-muted-foreground">
              <span className="size-2 rounded-full bg-emerald-500" /> Hub · all regions
            </div>
            <h1 className="mt-2 text-2xl font-semibold tracking-tight sm:text-3xl">Latency is down a fifth in two weeks</h1>
            <p className="mt-2 text-muted-foreground">p95 fell from 412 ms to 321 ms while traffic grew 43%.</p>
          </div>
          <Select value={range} onValueChange={setRange}>
            <SelectTrigger className="w-full sm:w-40" aria-label="Range">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="7">Last 7 days</SelectItem>
              <SelectItem value="14">Last 14 days</SelectItem>
            </SelectContent>
          </Select>
        </header>

        <section className="mt-8 grid grid-cols-2 gap-3 sm:gap-4 lg:grid-cols-4">
          {stats.map(({ label, value, change, good, up, icon: Icon }) => (
            <Card key={label}>
              <CardContent className="p-4 sm:p-5">
                <div className="flex items-center justify-between text-sm text-muted-foreground">
                  {label}
                  <Icon className="size-4" />
                </div>
                <div className="mt-2 text-2xl font-semibold tabular-nums sm:text-3xl">{value}</div>
                <div className={`mt-1 flex items-center gap-1 text-xs font-medium ${good ? "text-emerald-700 dark:text-emerald-400" : "text-red-600 dark:text-red-400"}`}>
                  {up ? <ArrowUpRight className="size-3.5" /> : <ArrowDownRight className="size-3.5" />}
                  {change}
                  <span className="font-normal text-muted-foreground">vs last week</span>
                </div>
              </CardContent>
            </Card>
          ))}
        </section>

        <Card className="mt-4 sm:mt-6">
          <CardHeader className="flex flex-col gap-3 space-y-0 sm:flex-row sm:items-center sm:justify-between">
            <div className="space-y-1.5">
              <CardTitle>Response time</CardTitle>
              <CardDescription>Daily {percentile}, in milliseconds</CardDescription>
            </div>
            <Tabs value={percentile} onValueChange={setPercentile}>
              <TabsList>
                <TabsTrigger value="p50">p50</TabsTrigger>
                <TabsTrigger value="p95">p95</TabsTrigger>
              </TabsList>
            </Tabs>
          </CardHeader>
          <CardContent className="px-2 sm:px-6">
            <div className="h-64">
              <ResponsiveContainer width="100%" height="100%">
                <AreaChart data={shown} margin={{ left: 0, right: 8, top: 8 }}>
                  <defs>
                    <linearGradient id="fill" x1="0" y1="0" x2="0" y2="1">
                      <stop offset="0%" stopColor="var(--chart-1)" stopOpacity={0.25} />
                      <stop offset="100%" stopColor="var(--chart-1)" stopOpacity={0} />
                    </linearGradient>
                  </defs>
                  <CartesianGrid vertical={false} stroke="var(--border)" />
                  <XAxis dataKey="day" {...axis} minTickGap={24} />
                  <YAxis {...axis} width={40} />
                  <Tooltip content={<ChartTooltip unit="ms" />} cursor={{ stroke: "var(--border)" }} />
                  <Area type="monotone" dataKey={percentile} name={percentile} stroke="var(--chart-1)" strokeWidth={2} fill="url(#fill)" />
                </AreaChart>
              </ResponsiveContainer>
            </div>
          </CardContent>
        </Card>

        <div className="mt-4 grid gap-4 sm:mt-6 sm:gap-6 lg:grid-cols-5">
          <Card className="lg:col-span-3">
            <CardHeader>
              <CardTitle>Requests</CardTitle>
              <CardDescription>Thousands per day</CardDescription>
            </CardHeader>
            <CardContent className="px-2 sm:px-6">
              <div className="h-48">
                <ResponsiveContainer width="100%" height="100%">
                  <BarChart data={shown} margin={{ left: 0, right: 8 }}>
                    <CartesianGrid vertical={false} stroke="var(--border)" />
                    <XAxis dataKey="day" {...axis} minTickGap={24} />
                    <YAxis {...axis} width={40} />
                    <Tooltip content={<ChartTooltip unit="k" />} cursor={{ fill: "var(--muted)" }} />
                    <Bar dataKey="requests" name="Requests" fill="var(--chart-1)" radius={[4, 4, 0, 0]} />
                  </BarChart>
                </ResponsiveContainer>
              </div>
            </CardContent>
          </Card>
          <Card className="lg:col-span-2">
            <CardHeader>
              <CardTitle>Slowest routes</CardTitle>
              <CardDescription>p95 today</CardDescription>
            </CardHeader>
            <CardContent>
              <ul className="space-y-3 text-sm">
                {[
                  ["/a/:id?view=preview", 612, "React"],
                  ["/a/:id/v/:version", 288, "HTML"],
                  ["/ws", 204, "Socket"],
                  ["/healthz", 3, "Probe"],
                ].map(([route, ms, kind]) => (
                  <li key={route as string} className="flex items-center gap-3">
                    <span className="min-w-0 flex-1 truncate font-mono text-xs">{route}</span>
                    <Badge variant="secondary">{kind}</Badge>
                    <span className="w-16 text-right tabular-nums">{ms} ms</span>
                  </li>
                ))}
              </ul>
            </CardContent>
          </Card>
        </div>
      </div>
    </main>
  );
}
