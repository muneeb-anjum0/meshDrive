import { createRoot } from "react-dom/client";
import { BrowserRouter } from "react-router";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { App } from "./auth";
import { Boundary } from "./components";
import "./style.css";
const root = document.getElementById("root");
if (root)
  createRoot(root).render(
    <Boundary>
      <QueryClientProvider client={new QueryClient()}>
        <BrowserRouter basename="/console">
          <App />
        </BrowserRouter>
      </QueryClientProvider>
    </Boundary>,
  );
