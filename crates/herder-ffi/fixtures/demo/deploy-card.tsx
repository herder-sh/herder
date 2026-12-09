import { useState } from "react";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Rocket, CheckCircle2, Clock } from "lucide-react";

const steps = [
  { name: "Build", done: true },
  { name: "Migrate database", done: true },
  { name: "Roll out to 3 regions", done: false },
];

export default function DeployCard() {
  const [shipped, setShipped] = useState(false);
  return (
    <div className="bg-background p-6 flex justify-center">
      <Card className="w-full max-w-md">
        <CardHeader>
          <div className="flex items-center justify-between">
            <CardTitle className="flex items-center gap-2">
              <Rocket className="h-5 w-5 text-primary" /> Release 0.29
            </CardTitle>
            <Badge variant={shipped ? "default" : "secondary"}>{shipped ? "Live" : "Ready"}</Badge>
          </div>
          <CardDescription>Three steps, two done.</CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          {steps.map((step) => (
            <div key={step.name} className="flex items-center gap-3 text-sm">
              {step.done || shipped ? (
                <CheckCircle2 className="h-4 w-4 text-emerald-500" />
              ) : (
                <Clock className="h-4 w-4 text-muted-foreground" />
              )}
              <span>{step.name}</span>
            </div>
          ))}
        </CardContent>
        <CardFooter>
          <Button className="w-full" onClick={() => setShipped(true)} disabled={shipped}>
            {shipped ? "Shipped" : "Ship it"}
          </Button>
        </CardFooter>
      </Card>
    </div>
  );
}
