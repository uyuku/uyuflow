// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "EPANETMac",
    platforms: [
        .macOS(.v14)
    ],
    products: [
        .library(name: "EPANETCore", targets: ["EPANETCore"]),
        .executable(name: "EPANETMac", targets: ["EPANETMac"])
    ],
    targets: [
        .target(
            name: "CEPANET",
            path: "Sources/CEPANET",
            exclude: [
                "LICENSE",
                "AUTHORS",
                "src/errors.dat"
            ],
            sources: ["src"],
            publicHeadersPath: "include",
            cSettings: [
                .headerSearchPath("include"),
                .headerSearchPath("src"),
                .headerSearchPath("src/util"),
                .unsafeFlags(["-w"])
            ]
        ),
        .target(
            name: "CSWMM",
            path: "Sources/CSWMM",
            exclude: [
                "LICENSE",
                "src/solver/xsect.dat",
                "src/solver/error.txt",
                "src/solver/toolkit_errors.txt",
                "src/solver/toolkit.c"
            ],
            sources: ["src"],
            publicHeadersPath: "include",
            cSettings: [
                .headerSearchPath("include"),
                .headerSearchPath("src"),
                .headerSearchPath("src/shared"),
                .headerSearchPath("src/solver"),
                .define("cstr_duplicate", to: "swmm_cstr_duplicate"),
                .define("cstr_isvalid", to: "swmm_cstr_isvalid"),
                .define("cstr_isnullterm", to: "swmm_cstr_isnullterm"),
                .define("HTcreate", to: "swmm_HTcreate"),
                .define("HTinsert", to: "swmm_HTinsert"),
                .define("HTfind", to: "swmm_HTfind"),
                .define("HTfree", to: "swmm_HTfree"),
                .define("mempool_create", to: "swmm_mempool_create"),
                .define("mempool_delete", to: "swmm_mempool_delete"),
                .define("mempool_reset", to: "swmm_mempool_reset"),
                .define("mempool_alloc", to: "swmm_mempool_alloc"),
                .define("findmatch", to: "swmm_findmatch"),
                .define("strcomp", to: "swmm_strcomp"),
                .define("match", to: "swmm_match"),
                .unsafeFlags(["-w"])
            ]
        ),
        .target(
            name: "EPANETCore",
            dependencies: ["CEPANET", "CSWMM"],
            path: "Sources/EPANETCore",
            swiftSettings: [
                .swiftLanguageMode(.v5)
            ]
        ),
        .executableTarget(
            name: "EPANETMac",
            dependencies: ["EPANETCore"],
            path: "Sources/EPANETMac",
            swiftSettings: [
                .swiftLanguageMode(.v5)
            ]
        ),
        .executableTarget(
            name: "EPANETSelfTest",
            dependencies: ["EPANETCore"],
            path: "Tests/EPANETCoreTests",
            swiftSettings: [
                .swiftLanguageMode(.v5)
            ]
        )
    ]
)
