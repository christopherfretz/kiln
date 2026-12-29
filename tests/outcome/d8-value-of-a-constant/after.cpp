using Word = int;
namespace app { using Word = long; }
namespace app {
constexpr int bytes() { return sizeof(Word); }
inline constexpr int kBytes = bytes() * 2;
struct Frame { char pad[kBytes]; };
int size() { return sizeof(Frame); }
const int* limit() { return &kBytes; }
}
