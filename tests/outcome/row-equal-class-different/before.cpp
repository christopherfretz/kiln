using Word = int;
namespace app { using Word = long; }
namespace old {
struct Frame { Word w; };
int size() { return sizeof(Frame); }
}
