<script lang="ts">
  import Icon from "../common/Icon.svelte";
  import { feedUI } from "../../lib/feeds.svelte";
  import { importOpmlFlow } from "../../lib/opml";
</script>

<div class="welcome">
  <div class="art">
    <Icon name="rss" size={34} stroke={2} />
  </div>
  <h2>Welcome to Lectern</h2>
  <p>Follow the sites you love. New articles show up here, ready to read — even offline.</p>
  <div class="ctas">
    <button class="btn btn-primary" onclick={() => (feedUI.addOpen = true)}><Icon name="plus" size={17} /> Add your first feed</button>
    <button class="btn btn-ghost" onclick={importOpmlFlow}><Icon name="upload" size={17} /> Import OPML</button>
  </div>
</div>

<style>
  .welcome { display: flex; flex-direction: column; align-items: center; text-align: center; padding: 64px 28px; }
  .art {
    display: grid; place-items: center; width: 76px; height: 76px; border-radius: var(--radius-l); margin-bottom: 18px;
    background: var(--accent-soft); color: var(--accent);
  }
  h2 { margin: 0; font-size: 20px; letter-spacing: -.02em; }
  p { margin: 8px 0 22px; color: var(--fg-muted); max-width: 300px; line-height: 1.5; }
  .ctas { display: flex; flex-direction: column; gap: 6px; width: min(260px, 100%); }
</style>
