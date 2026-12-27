import { ru } from './ru';

/**
 * Все видимые строки интерфейса. Для английского: создать en.ts с типом Messages,
 * здесь выбрать словарь и локаль. Форматирование дат и чисел берёт локаль отсюда же.
 */
export type Messages = typeof ru;
export const t: Messages = ru;
export const locale = 'ru-RU';
