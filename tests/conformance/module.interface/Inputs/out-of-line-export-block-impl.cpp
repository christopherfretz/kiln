// The implementation unit of out-of-line-lookup-past-export-block-*.cpp: the
// class is in an imported unit's `export` block.
module past_block;
namespace M2 { inline int ig(double) { return 2; } }
inline int ig(int) { return 1; }
using namespace M2;
using namespace M;
int S::in_unit() { return g(1.5) == 2 ? ig(1.5) : 3; }
