// WP-4560, [temp.friend]/1: namespace friends in a class template can
// await instantiation before they have a namespace entity to name.
//@ std: c++20
//@ expect: compile-ok
namespace sample {
template<class T> struct Entry;
template<class T> struct Entry {
  template<class U> friend struct EntryScope;
  template<class U> friend struct Entry;
  template<class U> friend void use_entry(Entry*, U);
  friend void check_entry();
};
template<class T> struct EntryScope {};

template<class Storage, unsigned Count = 16> struct Pool {
  template<class T> friend struct PoolItem;
};
template<class T> struct PoolItem {};

struct Ordinary { friend int; };
}
