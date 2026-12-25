// The namespaces of tag-beside-type-name-using-{pch,header-unit}.cpp.
namespace N { struct S {}; }
namespace M { typedef N::S S; }
namespace a { using N::S; typedef N::S S; }
namespace d { using a::S; }
namespace dk { using N::S; using a::S; }
