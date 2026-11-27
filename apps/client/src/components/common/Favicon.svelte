<script lang="ts">
  import { faviconUrl, firstLetter, hueFor } from "../../lib/util";

  let { siteUrl = "", url = "", title = "", size = 16 }: {
    siteUrl?: string;
    url?: string;
    title?: string;
    size?: number;
  } = $props();

  const src = $derived(faviconUrl(siteUrl, url));
  let failed = $state(false);
  let loaded = $state(false);
  $effect(() => {
    src;
    failed = false;
    loaded = false;
  });
  const hue = $derived(hueFor(title || url));
</script>

<span class="fav" style:width="{size}px" style:height="{size}px" style:--h={hue} style:font-size="{Math.round(size * 0.62)}px">
  {#if !loaded || failed}
    <span class="letter">{firstLetter(title || url)}</span>
  {/if}
  {#if src && !failed}
    <img {src} alt="" class:loaded onload={() => (loaded = true)} onerror={() => (failed = true)} loading="lazy" referrerpolicy="no-referrer" />
  {/if}
</span>

<style>
  .fav {
    position: relative; flex: none; display: inline-grid; place-items: center;
    border-radius: var(--radius-m); overflow: hidden;
  }
  .letter {
    position: absolute; inset: 0; display: grid; place-items: center;
    font-weight: 650; line-height: 1;
    background: hsl(var(--h) 52% 52%); color: hsl(var(--h) 60% 97%);
  }
  img { position: relative; width: 100%; height: 100%; object-fit: contain; opacity: 0; transition: opacity .2s; }
  img.loaded { opacity: 1; }
</style>
