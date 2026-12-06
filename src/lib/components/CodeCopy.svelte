<script lang="ts">
  /**
   * The copy icon of a code block in the reading view (READ-06). Reader.svelte mounts one
   * into each block once its HTML is in place. It copies the block's code and becomes a
   * check for a moment, as the strip's copy icon does (NAV-09). It stands on the box's top
   * padding line and shows while the pointer or the keyboard is in the block, in place of
   * the language label.
   */
  import { t } from "../i18n";
  import { ui } from "../state/ui.svelte";
  import { debounce } from "../utils/timing";
  import Icon from "./Icon.svelte";

  /** The strip's copy icon keeps its check as long (Main.svelte). */
  const COPIED_MS = 1500;

  /** The block's `<code>`: its text is what the icon copies. */
  let { code }: { code: HTMLElement } = $props();

  let copied = $state(false);
  const uncheck = debounce(() => {
    copied = false;
  }, COPIED_MS);
  $effect(() => () => uncheck.cancel());

  /** The write starts within the click: the webviews refuse one that no user gesture stands behind. */
  async function copy(): Promise<void> {
    // markdown-it ends a block's code with a line break that is not part of the code.
    const text = (code.textContent ?? "").replace(/\n$/, "");
    if (text === "") return;
    try {
      await navigator.clipboard.writeText(text);
    } catch (err) {
      console.error(err);
      ui.notify(t("errCopy"));
      return;
    }
    copied = true;
    uncheck();
  }
</script>

<!-- mousedown is cancelled so a click leaves the keyboard and the selection where they are. -->
<button
  type="button"
  class="code-copy"
  aria-label={copied ? t("ariaCopied") : t("ariaCopyCode")}
  onmousedown={(e) => e.preventDefault()}
  onclick={() => void copy()}
>
  <Icon name={copied ? "check" : "copy"} size={14} />
</button>

<style>
  /* The icon's right edge is where the language label ends. Opacity, not visibility, hides
   * it: a hidden button could not take the keyboard. */
  .code-copy {
    position: absolute;
    top: 0;
    right: calc(var(--md-code-pad-x) - (var(--md-code-pad-y) - 14px) / 2);
    display: flex;
    align-items: center;
    justify-content: center;
    width: var(--md-code-pad-y);
    height: var(--md-code-pad-y);
    border-radius: var(--radius-s);
    color: var(--c-text-faint);
    opacity: 0;
    user-select: none;
    -webkit-user-select: none;
    transition: color var(--dur-fast);
  }

  :global(.markdown pre:is(:hover, :focus-within)) > .code-copy {
    opacity: 1;
  }

  .code-copy:hover,
  .code-copy:focus-visible {
    color: var(--c-text);
  }

  /* The language label gives the corner to the icon while it shows. */
  :global(.markdown pre:is(:hover, :focus-within) > code[data-lang]::after) {
    visibility: hidden;
  }
</style>
