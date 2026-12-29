@rem The tool for add-ons (tools/backspin), built when it changed: .\backspin new my-addon
@rem It works with the Backspin that scripts\v2.ps1 started.
@rem What the tool calls itself when it says what to do next.
@set BACKSPIN_CALLED=.\backspin.cmd
@if not defined BACKSPIN_PROFILE set BACKSPIN_PROFILE=v2
@cargo run --quiet --locked --profile ship --manifest-path "%~dp0..\Cargo.toml" -p backspin-tool -- %*
