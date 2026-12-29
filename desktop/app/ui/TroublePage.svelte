<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import ListPage from "../../../extension/lib/ui/ListPage.svelte";
  import Troubleshoot from "../../../extension/lib/ui/Troubleshoot.svelte";
  import type { Result, Topic } from "../../../extension/lib/troubleshoot";
  import { version } from "../src-tauri/tauri.conf.json";
  import { FAILED, type Part } from "./popupView";
  // One part's troubleshooting page. Its checks are the app's own (troubleshoot.rs): this only names the part and the check, never a command.
  let { part, onaction, onback, onreport }: { part: Part; onaction: (id: string) => void; onback: () => void; onreport: () => void } = $props();
  let topic = $state<Topic | null>(null), error = $state("");
  onMount(async () => {
    try { topic = { title: FAILED[part], ...(await invoke<Omit<Topic, "title">>("troubleshoot", { part })) }; }
    catch (e) { error = String(e); }
  });
</script>

<ListPage title={FAILED[part]} {onback}>
  {#if topic}
    <Troubleshoot {topic} {version} {onaction} {onreport} run={(id) => invoke<Result>("troubleshoot_check", { part, id })} retry={() => invoke("troubleshoot_retry", { part })} copy={(text) => invoke("copy_text", { text })} />
  {:else if error}<p role="alert">{error}</p>
  {:else}<p data-activity="working">Checking…</p>{/if}
</ListPage>
