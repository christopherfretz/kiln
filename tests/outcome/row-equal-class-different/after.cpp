using Word = int;
namespace app { using Word = long; }
namespace app {
struct Frame { Word w; };
int size() { return sizeof(Frame); }
}
