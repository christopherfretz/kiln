// list old neu K mv::A
namespace q { struct K { enum { A = 1 }; }; }
namespace neu {}
namespace o { using namespace ::q; using namespace ::neu; }
namespace neu { namespace mv { using o::K::A; } }
namespace neu { struct K { enum { A = 7 }; }; }
namespace neu { namespace mv { using o::K::A; } }
