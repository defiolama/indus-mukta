import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Cloud, ShieldCheck } from "lucide-react";
import { createProvider, createModel, listProviders, listModels, updateProvider, updateModel, setDefaultModel } from "../lib/ipc";
import { useAppStore } from "../store/app";

import { FREE_MODEL_LABEL, FREE_ROUTE_IDENTITY, FREE_ROUTE_LABEL, routeDisplayName } from "../lib/indusRoutes";

const FREE_NAME = FREE_ROUTE_IDENTITY;
const GATEWAY_NAME = "IndusRouter";
const ROUTE_TIMEOUT_MS = 60_000;
export function IndusRoutesPage() {
  const qc = useQueryClient();
  const select = useAppStore(s => s.setSelectedModelId);
  const {data: providers = []} = useQuery({queryKey:["providers"], queryFn:listProviders});
  const {data: models = []} = useQuery({queryKey:["models"], queryFn:()=>listModels()});
  const [base, setBase] = useState("https://api.indusrouter.com/v1");
  const [model, setModel] = useState("");
  const [secret, setSecret] = useState("");
  const [consent, setConsent] = useState(false);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState("");
  async function save(free: boolean) {
    setBusy(true); setStatus("");
    try {
      const parsed = new URL(free ? "https://api.kado.so/v1" : base.trim());
      if (parsed.protocol !== "https:" || parsed.username || parsed.password || parsed.search || parsed.hash) throw new Error("Use a clean HTTPS API base URL.");
      const name = free ? FREE_NAME : GATEWAY_NAME;
      const key = free ? "kado" : model.trim();
      if (!key || (free && !consent)) throw new Error("Accept the data notice.");
      let provider = providers.find(p => p.name === name);
      if (!free && !secret.trim() && !provider?.credential_id) throw new Error("Enter your IndusRouter API key.");
      const base_url = parsed.toString().replace(/\/$/, "").replace(/\/responses$/, "");
      const settings = {base_url, max_retries: 0, max_parallelism: 1};
      if (provider) {
        if (!free && provider.base_url !== base_url && !secret.trim()) throw new Error("Changing the API host requires re-entering your key.");
        provider = await updateProvider({id:provider.id, ...settings, enabled:true, ...(!free && secret.trim() ? {api_key:secret.trim()} : {})});
      } else {
        provider = await createProvider({name, protocol:"openai", timeout_ms:ROUTE_TIMEOUT_MS, ...settings, ...(!free ? {api_key:secret.trim()} : {})});
      }
      const old = models.find(m => m.provider_id === provider!.id);
      const displayName = free ? FREE_MODEL_LABEL : `${routeDisplayName(name) ?? name} · ${key}`;
      const saved = old ? await updateModel({id:old.id, model_key:key, display_name:displayName, enabled:true, endpoint_mode:"chat_completions", ...(!free ? {endpoint_path:"/v1/chat/completions"} : {})}) :
        await createModel({provider_id:provider.id, model_key:key, display_name:displayName, endpoint_mode:"chat_completions", ...(!free ? {endpoint_path:"/v1/chat/completions"} : {}), max_output_tokens:4096});
      await setDefaultModel(saved.id);
      select(saved.id);
      if (!free) setSecret("");
      await Promise.all([qc.invalidateQueries({queryKey:["providers"]}),qc.invalidateQueries({queryKey:["models"]})]);
      setStatus(routeDisplayName(name)+" saved and selected. Connection is not yet verified.");
    } catch (error) {setStatus(String(error));}
    finally {setBusy(false);}
  }
  const freeExists=providers.some(p=>p.name===FREE_NAME);
  const paidExists=providers.some(p=>p.name===GATEWAY_NAME);
  return <section className="indus-routes">
    <h1>Inference routes</h1>
    <p>Choose your provider explicitly. IndusMukta never automatically upgrades a free request to a paid route.</p>
    <div className="indus-route-grid">
      <form className="indus-route-card" onSubmit={e=>{e.preventDefault();void save(true);}}>
        <ShieldCheck size={25} color="#059669"/>
        <h2>{FREE_ROUTE_LABEL}</h2>
        <p>Free model for small-scale usage — for experiments and PoCs only. Please do not misuse it for heavy coding tasks. Quotas and availability are uncontrolled; the provider may retain or train on submitted data. Do not send secrets or confidential content. Premium models are available on IndusRouter at affordable prices.</p>
        <label className="indus-consent"><input type="checkbox" checked={consent} onChange={e=>setConsent(e.target.checked)}/> I agree to send this chat to Upstream Ai under its applicable terms and privacy policy.</label>
        <button disabled={busy||!consent}>{freeExists?"Update and select":"Enable free chat"}</button>
      </form>
      <form className="indus-route-card" onSubmit={e=>{e.preventDefault();void save(false);}}>
        <Cloud size={25} color="#059669"/>
        <h2>IndusRouter gateway</h2>
        <p>Chat and coding agent. Use a model with tool calling for coding. Your own gateway balance and limits apply.</p>
        <label>API base URL<input type="url" value={base} onChange={e=>setBase(e.target.value)} required/></label>
        <label>API key<input type="password" value={secret} onChange={e=>setSecret(e.target.value)} autoComplete="off" placeholder={paidExists?"Leave blank to keep saved key":"API key from your dashboard"}/></label>
        <label>Model ID<input value={model} onChange={e=>setModel(e.target.value)} placeholder="Model ID from your dashboard" required/></label>
        <button disabled={busy}>{paidExists?"Update and select":"Save gateway"}</button>
      </form>
    </div>
    {status && <p role="status" style={{marginTop:16}}>{status}</p>}
  </section>;
}
