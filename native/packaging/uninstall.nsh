; Added to cargo-packager's NSIS script (see package.mjs), which does not know
; about the login item. `/P` is the uninstall that an update runs first: the
; setting has to survive that.
Section "un.LoginItem"
  ${GetOptions} $CMDLINE "/P" $R0
  ${If} ${Errors}
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${PRODUCTNAME}"
  ${EndIf}
SectionEnd
