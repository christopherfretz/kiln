namespace app::proj { inline int seen() { return 0; } }
namespace old::proj { inline int a() { return 1; } inline int R() { return 2; } }
int use() { return old::proj::a() + old::proj::R(); }
