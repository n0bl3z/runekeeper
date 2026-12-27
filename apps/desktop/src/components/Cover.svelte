<script lang="ts" module>
  import type { Cover } from '../lib/api/types';

  const files = import.meta.glob<string>('../assets/covers/*.webp', {
    eager: true,
    query: '?url',
    import: 'default',
  });
  const url = (cover: Cover) => files[`../assets/covers/${cover}.webp`];
  /** Где в кадре главный мотив: по нему центрируются маленькие превью. */
  const focus: Record<Cover, string> = {
    radiance: '80%',
    pilgrims: '36%',
    citadel: '72%',
    moonlit: '80%',
    ashen: '43%',
    ember: '76%',
    vigil: '64%',
    wanderer: '50%',
  };
</script>

<script lang="ts">
  /** thumb — маленькое превью мотива, wide — шапка: картинка справа, слева место под текст. */
  let {
    cover,
    thumb = false,
    wide = false,
  }: { cover: Cover; thumb?: boolean; wide?: boolean } = $props();
</script>

<img
  class={{ thumb, wide }}
  src={url(cover)}
  alt=""
  decoding="async"
  draggable="false"
  style:object-position={thumb ? `${focus[cover]} 45%` : wide ? '50% 58%' : '50% 40%'}
/>

<style>
  img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .wide {
    width: 72%;
    margin-left: auto;
    mask-image: linear-gradient(90deg, transparent, #000 45%);
  }
  .thumb {
    border-radius: var(--r-badge);
  }
</style>
