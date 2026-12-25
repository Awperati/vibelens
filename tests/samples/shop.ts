interface Item { name: string; price: number; }
type Id = string | number;
export enum Rarity { Common, Rare }
export class Shop {
  private items: Item[] = [];
  constructor(public owner: string) {}
  buy(item: Item, gold: number): boolean {
    if (gold < item.price) { return false; }
    this.items.push(item);
    return true;
  }
}
const shop: Shop = new Shop("Mara");
