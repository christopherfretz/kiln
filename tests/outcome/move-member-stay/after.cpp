namespace app::proj { inline int seen() { return 0; } inline int a() { return 1; } }
namespace old::proj { inline int R() { return 2; } }
int use() { return app::proj::a() + old::proj::R(); }
