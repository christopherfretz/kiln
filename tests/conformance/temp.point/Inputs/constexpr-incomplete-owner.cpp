// [temp.point]/7, [unique.ptr.single.dtor]: constructor cleanup, a
// defaulted destructor and reset all precede the pointee's definition.
// In the vector case the direct argument has a defined primary. The
// hold happens in the element deleter. Reduced from public code.
#include <memory>
#include <vector>
struct Owner {
  struct Impl;
  std::unique_ptr<Impl> p;
  Owner();
  ~Owner();
  void clear();
};
Owner::Owner() = default;
Owner::~Owner() = default;
void Owner::clear() { p.reset(); }
struct Owner::Impl {};

struct Item;
struct Set {
  std::vector<std::unique_ptr<Item>> v;
  Set() {}
  virtual ~Set();
};
struct Item { int x; };

struct Later;
void take(std::unique_ptr<Later> value = nullptr);
void call() { take(); }
struct Later {};

struct Element;
void clean(Element* p) { std::default_delete<Element[]>()(p); }
struct Element { ~Element(); };
