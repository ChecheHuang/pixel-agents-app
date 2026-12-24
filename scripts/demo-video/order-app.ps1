# 示範「電腦操作」用的假程式：老式的訂單輸入視窗，沒有網頁也沒有 API（資料只留在畫面上）
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
[System.Windows.Forms.Application]::EnableVisualStyles()
$form = New-Object System.Windows.Forms.Form -Property @{ Text = 'Order Entry'; ClientSize = '520,620'; FormBorderStyle = 'FixedSingle'; MaximizeBox = $false; StartPosition = 'Manual'; Location = '1180,150'; TopMost = $true; Font = (New-Object System.Drawing.Font 'Segoe UI', 13) }
function Add-Field([string]$Label, [int]$Top) {
    $form.Controls.Add((New-Object System.Windows.Forms.Label -Property @{ Text = $Label; Left = 24; Top = $Top + 4; Width = 130 }))
    $box = New-Object System.Windows.Forms.TextBox -Property @{ Name = $Label; AccessibleName = $Label; Left = 160; Top = $Top; Width = 330 }
    $form.Controls.Add($box)
    $box
}
$customer = Add-Field 'Customer' 30
$item = Add-Field 'Item' 84
$quantity = Add-Field 'Quantity' 138
$save = New-Object System.Windows.Forms.Button -Property @{ Text = 'Save order'; Left = 160; Top = 196; Width = 330; Height = 48 }
$list = New-Object System.Windows.Forms.ListView -Property @{ View = 'Details'; FullRowSelect = $true; Left = 24; Top = 270; Width = 466; Height = 280; AccessibleName = 'Orders' }
[void]$list.Columns.Add('Customer', 160); [void]$list.Columns.Add('Item', 200); [void]$list.Columns.Add('Qty', 90)
foreach ($row in @(@('Ben', 'Green tea', '2'), @('Carol', 'Mug', '1'))) { [void]$list.Items.Add((New-Object System.Windows.Forms.ListViewItem (, [string[]]$row))) }
$status = New-Object System.Windows.Forms.Label -Property @{ Left = 24; Top = 566; Width = 466; Height = 34; Text = '2 orders' }
$save.Add_Click({
        if (-not ($customer.Text -and $item.Text -and $quantity.Text)) { $status.Text = 'Please fill in every field'; return }
        [void]$list.Items.Add((New-Object System.Windows.Forms.ListViewItem (, [string[]]@($customer.Text, $item.Text, $quantity.Text))))
        $status.Text = "Saved. $($list.Items.Count) orders"
        $customer.Text = ''; $item.Text = ''; $quantity.Text = ''
    })
$form.Controls.AddRange(@($save, $list, $status))
$form.Add_Shown({ [Console]::Out.WriteLine("HWND $([int64]$form.Handle)"); [Console]::Out.Flush() })
[void]$form.ShowDialog()
