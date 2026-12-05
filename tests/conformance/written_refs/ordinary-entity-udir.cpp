// WP-4536: ordinary routes through directives for functional-cast type
// names, type-valued qualifiers, and unscoped enumerators. An ordinary
// plus ADL call retains both origins in the same context.
//@ std: c++20
//@ written-refs: ordinary-entity-udir.refs

namespace std {
struct error_code { explicit operator bool() const; };
namespace chrono {
template<class T> struct duration { explicit duration(T); };
using seconds = duration<long>;
inline namespace clocks { struct system_clock { static int now(); }; }
}
}

namespace llvm {
struct Policy { std::chrono::seconds Expiration, Interval; };
bool prune(Policy);
struct StringRef {};
struct Twine { Twine(StringRef); };
namespace sys::fs {
enum CreationDisposition : unsigned { CD_CreateAlways = 0 };
enum OpenFlags : unsigned { OF_None = 0 };
std::error_code openFileForWrite(const Twine&, int&, CreationDisposition, OpenFlags);
}
struct TarWriter { static int create(StringRef); };
}

bool llvm::prune(Policy p) {
  using namespace std::chrono;
  (void)seconds(0);
  (void)system_clock::now();
  (void)seconds(0);
  (void)seconds(0);
  return false;
}

using namespace llvm;
int TarWriter::create(StringRef path) {
  using namespace sys::fs;
  int fd;
  if (std::error_code ec = openFileForWrite(path, fd, CD_CreateAlways, OF_None))
    return 1;
  return 0;
}

namespace durations { using namespace std::chrono; }
namespace other { using namespace durations; }
void through_chain() {
  using namespace durations;
  using namespace other;
  (void)seconds(1);
}

namespace td1 { struct TD {}; }
namespace td2 { typedef td1::TD TD; }
using namespace td1;
using namespace td2;
TD w;

namespace Q {
using namespace td1;
using namespace td2;
}
Q::TD q;

namespace Mixed {
struct Type {};
namespace aliases { using Type = Mixed::Type; }
using namespace aliases;
Type mixed;
}
