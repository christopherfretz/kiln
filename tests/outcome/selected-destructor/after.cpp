using Word = int;
namespace app { using Word = long; }
void close(int);
namespace app {
template<class T> struct Slot {
  ~Slot() requires (sizeof(Word) == sizeof(int)) { close(1); }
  ~Slot() requires (sizeof(Word) != sizeof(int)) { close(2); }
};
void use() { Slot<char> s; }
}
