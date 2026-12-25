module;
#include <algorithm>
#include <iterator>
#include <list>
#include <map>
#include <ostream>
#include <sstream>
#include <unordered_set>
export module pvfs;

export int map_size();
export int set_size();
export int list_size();
export int printed();

module :private;

struct Key {
  int v;
  friend bool operator<(const Key &a, const Key &b) { return a.v < b.v; }
  friend bool operator==(const Key &a, const Key &b) { return a.v == b.v; }
  friend std::ostream &operator<<(std::ostream &os, const Key &k) { return os << k.v; }
};
struct Hash { std::size_t operator()(const Key &) const { return 0; } };

int map_size() { std::map<Key, int> m; m[Key{1}] = 1; m[Key{2}] = 2; m[Key{1}] = 3; return int(m.size()); }
int set_size() { std::unordered_set<Key, Hash> s; s.insert(Key{1}); s.insert(Key{2}); s.insert(Key{1}); return int(s.size()); }
int list_size() { std::list<Key> l{Key{1}, Key{2}, Key{1}}; l.remove(Key{1}); return int(l.size()); }
int printed() {
  std::list<Key> l{Key{1}, Key{2}};
  std::ostringstream os;
  std::copy(l.begin(), l.end(), std::ostream_iterator<Key>(os));
  return os.str() == "12" ? 1 : 0;
}
