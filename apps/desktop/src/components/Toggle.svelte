<script lang="ts">
  /** Флажок (таблицы, согласия) или переключатель (настройки). Внутри обычный checkbox. */
  let {
    checked,
    label,
    kind = 'check',
    disabled = false,
    onchange,
  }: {
    checked: boolean;
    label: string;
    kind?: 'check' | 'switch';
    disabled?: boolean;
    onchange: (checked: boolean) => void;
  } = $props();
</script>

<span class="hit">
  <input
    type="checkbox"
    role={kind === 'switch' ? 'switch' : undefined}
    class={kind}
    {checked}
    {disabled}
    aria-label={label}
    onchange={(e) => {
      const next = e.currentTarget.checked;
      // Положение задаёт только checked: после отказа или отмены флажок остаётся прежним.
      e.currentTarget.checked = checked;
      onchange(next);
    }}
  />
</span>

<style>
  .hit {
    position: relative;
    display: inline-grid;
    place-items: center;
    min-width: 40px;
    min-height: 40px;
  }
  input {
    appearance: none;
    margin: 0;
    cursor: pointer;
    border: 1px solid var(--line-strong);
    background: #12171a;
  }
  /* Зона нажатия больше самого флажка. */
  input::after {
    content: '';
    position: absolute;
    inset: 0;
  }
  .check {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: 5px;
  }
  .check::before {
    content: '';
    width: 13px;
    height: 7px;
    margin-top: -4px;
    border: solid var(--gold-ink);
    border-width: 0 0 2.4px 2.4px;
    rotate: -45deg;
    opacity: 0;
  }
  input:checked {
    background: var(--gold);
    border-color: var(--gold-bright);
  }
  .check:checked::before {
    opacity: 1;
  }
  .switch {
    width: 50px;
    height: 28px;
    border-radius: 14px;
  }
  .switch::before {
    content: '';
    display: block;
    width: 20px;
    height: 20px;
    margin: 3px;
    border-radius: 50%;
    background: var(--text-2);
    transition: translate 0.15s;
  }
  .switch:checked::before {
    translate: 22px 0;
    background: #fff8e6;
  }
  input:disabled {
    opacity: 0.45;
    cursor: default;
  }
</style>
