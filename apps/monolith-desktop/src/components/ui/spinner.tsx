import * as React from "react";
import { Loader2 } from "lucide-react";
import { cn } from "@/lib/utils";

/** 加载指示器（Loader2 旋转） */
function Spinner({
  className,
  ...props
}: React.ComponentProps<"svg">) {
  return (
    <Loader2
      data-slot="spinner"
      className={cn("animate-spin text-muted-foreground", className)}
      {...props}
    />
  );
}

export { Spinner };
