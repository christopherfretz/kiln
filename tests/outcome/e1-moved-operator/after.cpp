namespace app { struct Key { int id; }; }
namespace core {
enum class Mode { None = 0, Read = 1 };
constexpr Mode operator&(Mode a, Mode b) { return Mode(int(a) & int(b)); }
template<class K, class V> struct Bucket {
  K first; V second;
  K& getFirst() { return first; }
};
template<class K, class V> struct Table {
  Bucket<K, V>* slot;
  K* keyAt() { Bucket<K, V>* b = slot; return &b->getFirst(); }
};
}
app::Key* use(core::Table<app::Key, int>& t) { return t.keyAt(); }
core::Mode both(core::Mode a, core::Mode b) { return a & b; }
