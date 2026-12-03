//! `ItemStack`: an item id, a count, a damage/metadata value and an
//! optional tag, with the NBT and wire conversions vanilla uses.

use mc_core::nbt::{NbtCompound, Tag, tag_id};

use super::ItemRegistry;

/// A stack of items. Equality is `ItemStack.areItemStacksEqual`: item,
/// size, damage and tag.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemStack {
    /// Item id (a registered item).
    pub item: u16,
    /// `stackSize` (a Java `int`; NBT and the wire keep its low byte).
    pub size: i32,
    damage: i32,
    /// `stackTagCompound`.
    pub tag: Option<NbtCompound>,
}

/// The fields of a stack as `writeItemStackToBuffer` sends them.
#[derive(Debug, Clone, PartialEq)]
pub struct WireStack {
    /// Item id.
    pub item_id: i16,
    /// `(byte) stackSize`.
    pub count: i8,
    /// `(short) damage`.
    pub damage: i16,
    /// The tag when the item shares it.
    pub tag: Option<NbtCompound>,
}

impl ItemStack {
    /// `new ItemStack(item, size, damage)`: a negative damage becomes 0.
    #[must_use]
    pub fn new(item: u16, size: i32, damage: i32) -> Self {
        Self {
            item,
            size,
            damage: damage.max(0),
            tag: None,
        }
    }

    /// `getItemDamage()` / `getMetadata()`.
    #[must_use]
    pub fn damage(&self) -> i32 {
        self.damage
    }

    /// `setItemDamage`, with the constructor's clamp.
    pub fn set_damage(&mut self, damage: i32) {
        self.damage = damage.max(0);
    }

    /// `splitStack(amount)`: removes up to `amount` items and returns them.
    #[must_use]
    pub fn split(&mut self, amount: i32) -> Self {
        let taken = amount.min(self.size);
        self.size -= taken;
        let mut out = self.clone();
        out.size = taken;
        out
    }

    /// `isItemEqual(other)`: same item id and damage.
    #[must_use]
    pub fn is_item_equal(&self, other: &Self) -> bool {
        self.item == other.item && self.damage == other.damage
    }

    /// `hasDisplayName()` / `getDisplayName()`: returns `tag.display.Name`
    /// when `display` is a compound and `Name` is a string.
    #[must_use]
    pub fn custom_display_name(&self) -> Option<&str> {
        let tag = self.tag.as_ref()?;
        let display = match tag.get("display") {
            Some(mc_core::nbt::Tag::Compound(c)) => c,
            _ => return None,
        };
        match display.get("Name") {
            Some(mc_core::nbt::Tag::String(s)) => Some(s.as_str()),
            _ => None,
        }
    }

    /// `ItemStack.getDisplayName()`: custom name if set, otherwise the item's
    /// localized (`en_US`) display name.
    #[must_use]
    pub fn display_name<'a>(&'a self, items: &'a ItemRegistry) -> &'a str {
        self.custom_display_name()
            .unwrap_or_else(|| items.get(i32::from(self.item)).map_or("", |i| i.display_name))
    }

    /// `ItemStack.setStackDisplayName(name)`.
    pub fn set_stack_display_name(&mut self, name: &str) {
        let tag = self.tag.get_or_insert_with(NbtCompound::new);
        if !tag.has_key_of_type("display", tag_id::COMPOUND) {
            tag.insert("display", Tag::Compound(NbtCompound::new()));
        }
        if let Some(Tag::Compound(display)) = tag.get_mut("display") {
            display.set_string("Name", name);
        }
    }

    /// `ItemStack.func_135074_t()` (`clearCustomName`): removes `display.Name`,
    /// pruning empty `display` and empty `stackTagCompound`.
    pub fn clear_custom_display_name(&mut self) {
        if let Some(tag) = &mut self.tag {
            let remove_display = if let Some(Tag::Compound(display)) = tag.get_mut("display") {
                display.remove("Name");
                display.is_empty()
            } else {
                false
            };
            if remove_display {
                tag.remove("display");
                if tag.is_empty() {
                    self.tag = None;
                }
            }
        }
    }

    /// `ItemStack.getRepairCost()`: `RepairCost` int tag, or `0`.
    #[must_use]
    pub fn repair_cost(&self) -> i32 {
        self.tag
            .as_ref()
            .filter(|t| t.has_key_of_type("RepairCost", tag_id::INT))
            .map_or(0, |t| t.get_int("RepairCost"))
    }

    /// `ItemStack.setRepairCost(cost)`.
    pub fn set_repair_cost(&mut self, cost: i32) {
        let tag = self.tag.get_or_insert_with(NbtCompound::new);
        tag.set_int("RepairCost", cost);
    }

    /// `ItemStack.getMaxDurability()`.
    #[must_use]
    pub fn max_durability(&self, items: &ItemRegistry) -> i32 {
        items.get(i32::from(self.item)).map_or(0, |i| i.max_damage)
    }

    /// `EnchantmentHelper.getEnchantments(stack)`: ordered `(id, lvl)` pairs
    /// from `StoredEnchantments` (for `ItemEnchantedBook`) or `ench`.
    #[must_use]
    pub fn enchantments(&self, items: &ItemRegistry) -> Vec<(i16, i32)> {
        let Some(tag) = &self.tag else {
            return Vec::new();
        };
        let key = if items
            .get(i32::from(self.item))
            .is_some_and(|i| i.class == "ItemEnchantedBook")
        {
            "StoredEnchantments"
        } else {
            "ench"
        };
        if !tag.has_key_of_type(key, tag_id::LIST) {
            return Vec::new();
        }
        let list = tag.get_list(key, tag_id::COMPOUND);
        let mut out: Vec<(i16, i32)> = Vec::with_capacity(list.len());
        for i in 0..list.len() {
            let entry = list.get_compound_at(i);
            let id = entry.get_short("id");
            let lvl = i32::from(entry.get_short("lvl"));
            if let Some(existing) = out.iter_mut().find(|(eid, _)| *eid == id) {
                existing.1 = lvl;
            } else {
                out.push((id, lvl));
            }
        }
        out
    }

    /// `EnchantmentHelper.setEnchantments(map, stack)`.
    pub fn set_enchantments(&mut self, enchants: &[(i16, i32)], items: &ItemRegistry) {
        let is_book = items
            .get(i32::from(self.item))
            .is_some_and(|i| i.class == "ItemEnchantedBook");
        if is_book {
            for &(id, lvl) in enchants {
                self.add_stored_enchantment(id, lvl);
            }
            return;
        }
        if enchants.is_empty() {
            if let Some(tag) = &mut self.tag {
                tag.remove("ench");
            }
            return;
        }
        let mut list = mc_core::nbt::NbtList::new();
        for &(id, lvl) in enchants {
            let mut entry = NbtCompound::new();
            entry.set_short("id", id);
            entry.set_short("lvl", lvl as i16);
            list.push(Tag::Compound(entry));
        }
        let tag = self.tag.get_or_insert_with(NbtCompound::new);
        tag.insert("ench", Tag::List(list));
    }

    /// `EnchantmentHelper.getEnchantmentLevel(id, stack)`: the level of the
    /// first entry of `ench` with that id (0 when there is none).
    #[must_use]
    pub fn enchantment_level(&self, id: i16) -> i32 {
        let Some(tag) = &self.tag else {
            return 0;
        };
        let list = tag.get_list("ench", tag_id::COMPOUND);
        (0..list.len())
            .map(|i| list.get_compound_at(i))
            .find(|e| e.get_short("id") == id)
            .map_or(0, |e| i32::from(e.get_short("lvl")))
    }

    /// `Item.isItemTool(stack)`: true for single-stack damageable items,
    /// single books (`ItemBook`), and false for enchanted books.
    #[must_use]
    pub fn is_item_tool(&self, items: &ItemRegistry) -> bool {
        let Some(item) = items.get(i32::from(self.item)) else {
            return false;
        };
        match item.class {
            "ItemBook" => self.size == 1,
            "ItemEnchantedBook" => false,
            _ => item.max_stack_size == 1 && item.damageable,
        }
    }

    /// `ItemStack.isItemEnchanted()`: has an `ench` list tag.
    #[must_use]
    pub fn is_enchanted(&self) -> bool {
        self.tag
            .as_ref()
            .is_some_and(|t| t.has_key_of_type("ench", tag_id::LIST))
    }

    /// `ItemStack.isItemEnchantable()`.
    #[must_use]
    pub fn is_enchantable(&self, items: &ItemRegistry) -> bool {
        self.is_item_tool(items) && !self.is_enchanted()
    }

    /// `ItemStack.addEnchantment(enchantment, level)`.
    ///
    /// Note: vanilla narrows `level` to `byte` before storing it as a `short`.
    pub fn add_enchantment(&mut self, id: i16, level: i32) {
        let tag = self.tag.get_or_insert_with(NbtCompound::new);
        let mut list = if tag.has_key_of_type("ench", tag_id::LIST) {
            tag.get_list("ench", tag_id::COMPOUND).clone()
        } else {
            mc_core::nbt::NbtList::new()
        };
        let mut entry = NbtCompound::new();
        entry.set_short("id", id);
        entry.set_short("lvl", i16::from(level as i8));
        list.push(Tag::Compound(entry));
        tag.insert("ench", Tag::List(list));
    }

    /// `ItemEnchantedBook.addEnchantment(stack, data)`: updates or appends to
    /// `StoredEnchantments`.
    pub fn add_stored_enchantment(&mut self, id: i16, level: i32) {
        let tag = self.tag.get_or_insert_with(NbtCompound::new);
        let mut list = if tag.has_key_of_type("StoredEnchantments", tag_id::LIST) {
            tag.get_list("StoredEnchantments", tag_id::COMPOUND).clone()
        } else {
            mc_core::nbt::NbtList::new()
        };
        let mut found = false;
        for i in 0..list.len() {
            let entry = list.get_compound_at(i);
            if entry.get_short("id") == id {
                if i32::from(entry.get_short("lvl")) < level {
                    let mut updated = entry.clone();
                    updated.set_short("lvl", level as i16);
                    list.set(i, Tag::Compound(updated));
                }
                found = true;
                break;
            }
        }
        if !found {
            let mut entry = NbtCompound::new();
            entry.set_short("id", id);
            entry.set_short("lvl", level as i16);
            list.push(Tag::Compound(entry));
        }
        tag.insert("StoredEnchantments", Tag::List(list));
    }

    /// `getMaxStackSize()` (1 for an unregistered item).
    #[must_use]
    pub fn max_stack_size(&self, items: &ItemRegistry) -> i32 {
        items
            .get(i32::from(self.item))
            .map_or(1, |i| i.max_stack_size)
    }

    /// `isItemStackDamageable()`: the item has durability and the stack is
    /// not `Unbreakable`.
    #[must_use]
    pub fn is_damageable(&self, items: &ItemRegistry) -> bool {
        items
            .get(i32::from(self.item))
            .is_some_and(|i| i.max_damage > 0)
            && !self.tag.as_ref().is_some_and(|t| t.get_bool("Unbreakable"))
    }

    /// `isItemDamaged()`.
    #[must_use]
    pub fn is_damaged(&self, items: &ItemRegistry) -> bool {
        self.is_damageable(items) && self.damage > 0
    }

    /// `isStackable()`.
    #[must_use]
    pub fn is_stackable(&self, items: &ItemRegistry) -> bool {
        self.max_stack_size(items) > 1 && !self.is_damaged(items)
    }

    /// `getHasSubtypes()`.
    #[must_use]
    pub fn has_subtypes(&self, items: &ItemRegistry) -> bool {
        items
            .get(i32::from(self.item))
            .is_some_and(|i| i.has_subtypes)
    }

    /// `areItemStackTagsEqual(self, other)`.
    #[must_use]
    pub fn tags_equal(&self, other: &ItemStack) -> bool {
        match (&self.tag, &other.tag) {
            (None, Some(_)) => false,
            (None, None) => true,
            (Some(a), b) => b.as_ref() == Some(a),
        }
    }

    /// `ItemStack.loadItemStackFromNBT`: `None` when `id` is not a
    /// registered item. `Count` is read as a signed byte and kept as is.
    #[must_use]
    pub fn read_nbt(nbt: &NbtCompound, items: &ItemRegistry) -> Option<Self> {
        let item = items.get(i32::from(nbt.get_short("id")))?;
        let mut stack = Self::new(
            item.id,
            i32::from(nbt.get_byte("Count")),
            i32::from(nbt.get_short("Damage")),
        );
        if nbt.has_key_of_type("tag", tag_id::COMPOUND) {
            stack.tag = nbt.get_compound("tag").ok().cloned();
        }
        Some(stack)
    }

    /// `writeToNBT`: `id`, `Count`, `Damage` and `tag` (Java narrowing
    /// casts).
    pub fn write_nbt(&self, nbt: &mut NbtCompound) {
        nbt.set_short("id", self.item as i16);
        nbt.set_byte("Count", self.size as i8);
        nbt.set_short("Damage", self.damage as i16);
        if let Some(tag) = &self.tag {
            nbt.insert("tag", Tag::Compound(tag.clone()));
        }
    }

    /// `writeItemStackToBuffer`: the tag goes along when the item is
    /// damageable or shares its tag (every vanilla item does).
    #[must_use]
    pub fn to_wire(&self, items: &ItemRegistry) -> WireStack {
        let share = items
            .get(i32::from(self.item))
            .is_none_or(|i| i.damageable || i.share_tag);
        WireStack {
            item_id: self.item as i16,
            count: self.size as i8,
            damage: self.damage as i16,
            tag: if share { self.tag.clone() } else { None },
        }
    }

    /// `readItemStackFromBuffer`: `None` when the item id is not registered
    /// (vanilla builds a stack with a null item that every handler rejects).
    #[must_use]
    pub fn from_wire(
        item_id: i16,
        count: i8,
        damage: i16,
        tag: Option<NbtCompound>,
        items: &ItemRegistry,
    ) -> Option<Self> {
        let item = items.get(i32::from(item_id))?;
        let mut stack = Self::new(item.id, i32::from(count), i32::from(damage));
        stack.tag = tag;
        Some(stack)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nbt_round_trip_and_clamps() {
        let items = ItemRegistry::vanilla();
        let mut nbt = NbtCompound::new();
        nbt.set_short("id", 276);
        nbt.set_byte("Count", -3);
        nbt.set_short("Damage", -7);
        nbt.set_int("tag", 5); // not a compound: ignored
        let stack = ItemStack::read_nbt(&nbt, &items).unwrap();
        assert_eq!((stack.item, stack.size, stack.damage()), (276, -3, 0));
        assert!(stack.tag.is_none());

        let mut out = NbtCompound::new();
        let mut tagged = ItemStack::new(1, 300, 70_000);
        tagged.tag = Some(NbtCompound::new());
        tagged.write_nbt(&mut out);
        assert_eq!(out.get_byte("Count"), 300_i32 as i8);
        assert_eq!(out.get_short("Damage"), 70_000_i32 as i16);
        assert!(out.has_key_of_type("tag", tag_id::COMPOUND));

        nbt.set_short("id", 26);
        assert!(ItemStack::read_nbt(&nbt, &items).is_none(), "no item form");
        assert!(ItemStack::from_wire(5000, 1, 0, None, &items).is_none());
        assert_eq!(
            ItemStack::from_wire(1, 1, -1, None, &items)
                .unwrap()
                .damage(),
            0
        );
    }
}
