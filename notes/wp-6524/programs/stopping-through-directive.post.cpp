// list old neu h mv::h
namespace q { constexpr int h(int) { return 1; } }
namespace neu {}
namespace o { using namespace q; using namespace ::neu; }
namespace neu { namespace mv { using o::h; } }
namespace neu { constexpr int h(long) { return 7; } }
namespace neu { namespace mv { using o::h; } }
