@echo off
schtasks /Create /TN "MiqatAdzan" /TR "\"%~dp0miqat-adzan.exe\" --tray" /SC ONLOGON /RL LIMITED /F
echo Selesai. Setelah login Windows aplikasi langsung hidup di tray (tanpa jendela). Double-click ikon tray untuk menampilkan jendela. Keluar dari menu tray.
pause
