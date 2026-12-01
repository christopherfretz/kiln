namespace a2 { extern "C" int cf(int = 1); }
namespace b { extern "C" int cf(int); }
namespace a {}
namespace u { using namespace a; using namespace b; int r = cf(); }
