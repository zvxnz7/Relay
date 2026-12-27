# Build bundled native dependencies against the same SDK as the Rust target.
if(NOT DEFINED ENV{RELAY_IOS_SDKROOT} OR NOT DEFINED ENV{RELAY_IOS_ARCH})
    message(FATAL_ERROR "Use scripts/build-rust.sh to select an iOS SDK and architecture")
endif()
set(CMAKE_SYSTEM_NAME iOS)
set(CMAKE_OSX_SYSROOT "$ENV{RELAY_IOS_SDKROOT}" CACHE PATH "Selected iOS SDK" FORCE)
set(CMAKE_OSX_ARCHITECTURES "$ENV{RELAY_IOS_ARCH}" CACHE STRING "Selected architecture" FORCE)
set(CMAKE_OSX_DEPLOYMENT_TARGET "16.0" CACHE STRING "Minimum iOS version" FORCE)
